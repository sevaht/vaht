//! Recording a key chord for a program that asks
//! ([`vaht_ipc::Request::RecordChord`]).
//!
//! The next one pressed is told to it instead of doing anything, so that a
//! chord vaht binds can be recorded too.
//!
//! The IPC reply waits for the press. Escape alone, the keyboard's focus
//! moving on or the session locking ends the recording with no chord. One
//! recording runs at a time; a new one ends the one before.

use vaht_ipc::Reply;

use crate::Compositor;
use crate::config::KeyChord;
use crate::focus_target::FocusTarget;
use crate::ipc::{Answer, IpcServer};

/// A recording waiting for its press.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChordRecording {
    /// The IPC connection to answer.
    connection: u64,
    /// What had the keyboard when it began.
    focus: Option<FocusTarget>,
}

impl Compositor {
    /// Takes the next chord pressed for IPC connection `connection`.
    ///
    /// It is answered at once, with none, if the session is locked.
    pub(crate) fn start_chord_recording(&mut self, connection: u64) -> Answer {
        if self.session_lock.is_locked() {
            return Answer::Now(Reply::Chord { name: None });
        }
        self.end_chord_recording(None);
        tracing::info!("recording the next key chord");
        self.chord_recording = Some(ChordRecording {
            connection,
            focus: self.keyboard_focus.clone(),
        });
        Answer::Later
    }

    /// Ends the recording waiting, if any, with `chord`, or none.
    pub(crate) fn end_chord_recording(&mut self, chord: Option<KeyChord>) {
        let Some(recording) = self.chord_recording.take() else {
            return;
        };
        let name = chord
            .filter(|&chord| chord != KeyChord::escape())
            .map(|chord| chord.to_string());
        tracing::debug!(?name, "key chord recorded");
        IpcServer::answer_later(self, recording.connection, &Reply::Chord { name });
    }

    /// Follows the recording waiting.
    ///
    /// It ends once the keyboard's focus moves on or the session locks, and is
    /// forgotten if its program goes.
    pub(crate) fn follow_chord_recording(&mut self) {
        let Some(recording) = &self.chord_recording else {
            return;
        };
        let is_asking = self
            .ipc
            .as_ref()
            .is_some_and(|server| server.is_connected(recording.connection));
        if !is_asking {
            self.chord_recording = None;
        } else if recording.focus != self.keyboard_focus || self.session_lock.is_locked() {
            self.end_chord_recording(None);
        }
    }
}
