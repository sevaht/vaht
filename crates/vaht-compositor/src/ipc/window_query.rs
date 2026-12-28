//! Which windows a client means, and waiting for them.

use vaht_ipc::{Reply, WaitUntil, WindowDescription, WindowMatch};

use super::{Answer, IpcServer};
use crate::Compositor;
use crate::config::WindowMatcher;
use crate::window_manager::{Window, Workspace};

/// The windows a client asks for: a window matcher, and what only a window
/// that is open has.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct WindowQuery {
    /// Its id.
    id: Option<u64>,
    /// Its program's process.
    pid: Option<i32>,
    /// The connector of the output it is on.
    output: Option<String>,
    /// What bindings and rules match by too.
    matcher: WindowMatcher,
}

impl WindowQuery {
    /// Reads `written`, or returns what is wrong with it.
    pub(super) fn parse(written: WindowMatch) -> Result<Self, String> {
        /// Reads `value` of the key `key`, if it was given.
        fn read<T: serde::de::DeserializeOwned>(
            key: &str,
            value: Option<serde_json::Value>,
        ) -> Result<Option<T>, String> {
            value
                .map(serde_json::from_value)
                .transpose()
                .map_err(|error| format!("`{key}` of a window match: {error}"))
        }

        let WindowMatch(mut keys) = written;
        Ok(Self {
            id: read("id", keys.remove("id"))?,
            pid: read("pid", keys.remove("pid"))?,
            output: read("output", keys.remove("output"))?,
            matcher: serde_json::from_value(serde_json::Value::Object(keys)).map_err(|error| {
                format!("a window match also takes `id`, `pid` and `output`, but: {error}")
            })?,
        })
    }

    /// Returns whether `window`, which `description` describes, matches while
    /// `current` is the workspace shown.
    fn matches(
        &self,
        window: &Window,
        description: &WindowDescription,
        current: Workspace,
    ) -> bool {
        self.id.is_none_or(|id| id == description.id)
            && self.pid.is_none_or(|pid| Some(pid) == description.pid)
            && self
                .output
                .as_ref()
                .is_none_or(|output| Some(output) == description.output.as_ref())
            && self.matcher.matches(window, current)
    }
}

/// A client waiting for a window to open or close.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowWait {
    /// The IPC connection to answer.
    connection: u64,
    /// The windows meant.
    query: WindowQuery,
    /// What of them is waited for.
    until: WaitUntil,
}

impl WindowWait {
    /// Returns the answer, if what is waited for is so while `matching` are the
    /// windows that match.
    fn answer(&self, matching: Vec<WindowDescription>) -> Option<Reply> {
        let is_over = match self.until {
            WaitUntil::Open => !matching.is_empty(),
            WaitUntil::Closed => matching.is_empty(),
        };
        is_over.then_some(Reply::Windows { windows: matching })
    }
}

impl Compositor {
    /// Describes the windows that match `query`, topmost first.
    ///
    /// One its client has not drawn yet is on no output, so it does not.
    pub(super) fn windows_matching(&self, query: &WindowQuery) -> Vec<WindowDescription> {
        let current = self.window_manager.current_workspace();
        self.window_manager
            .windows_top_down()
            .zip(self.window_infos())
            .filter(|(window, description)| {
                window.is_placed() && query.matches(window, description, current)
            })
            .map(|(_, description)| description)
            .collect()
    }

    /// Answers IPC connection `connection` once the windows `written` means
    /// are as `until` says: at once if they are.
    pub(super) fn wait_for_window(
        &mut self,
        connection: u64,
        written: WindowMatch,
        until: WaitUntil,
    ) -> Answer {
        let query = match WindowQuery::parse(written) {
            Ok(query) => query,
            Err(message) => return Answer::Now(super::not_understood(message)),
        };
        let wait = WindowWait {
            connection,
            query,
            until,
        };
        if let Some(reply) = wait.answer(self.windows_matching(&wait.query)) {
            return Answer::Now(reply);
        }
        tracing::debug!(?wait, "an IPC client waits for a window");
        self.window_waits.push(wait);
        Answer::Later
    }

    /// Answers the clients whose wait for a window is over, and forgets those
    /// that are gone.
    pub(crate) fn follow_window_waits(&mut self) {
        for wait in std::mem::take(&mut self.window_waits) {
            let is_asking = self
                .ipc
                .as_ref()
                .is_some_and(|server| server.is_connected(wait.connection));
            if !is_asking {
                continue;
            }
            match wait.answer(self.windows_matching(&wait.query)) {
                // What it asked meanwhile is answered too, which may be
                // another wait.
                Some(reply) => IpcServer::answer_later(self, wait.connection, &reply),
                None => self.window_waits.push(wait),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::numbers(r#"{"id":7,"pid":12,"workspace":2,"output":"DP-1"}"#)]
    #[case::states(r#"{"focused":true,"minimized":"any","workspace":"current"}"#)]
    #[case::texts(r#"{"app_id":"kitty","title":{"regex":"a.*"},"not":{"tag":"b"}}"#)]
    #[case::every_window("{}")]
    fn a_match_is_read_from_json(#[case] written: &str) {
        let read = WindowQuery::parse(serde_json::from_str(written).expect(written));
        assert!(read.is_ok(), "{read:?}");
    }

    #[rstest]
    #[case::unknown_key(r#"{"class":"kitty"}"#, "unknown field `class`")]
    #[case::id_as_text(r#"{"id":"seven"}"#, "`id` of a window match")]
    #[case::workspace_zero(r#"{"workspace":0}"#, "workspace number from 1")]
    #[case::bad_regex(r#"{"title":{"regex":"("}}"#, "regex parse error")]
    fn mistakes_are_explained(#[case] written: &str, #[case] expected: &str) {
        let error =
            WindowQuery::parse(serde_json::from_str(written).expect(written)).expect_err(written);
        assert!(error.contains(expected), "{error}");
    }
}
