//! A connection to vaht's IPC socket that waits on GTK's main loop.
//!
//! It speaks as [`vaht_ipc::Client`] does, a line of JSON each way, but its
//! reads and writes are GIO's: a window's requests and events are answered
//! on the main loop, with no thread of their own and nothing handed between
//! threads.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use vaht_ipc::{ClientError, Event, EventKind, MAX_MESSAGE_BYTES, Reply, Request};

/// A connection to the vaht this program runs under.
///
/// A clone is the same connection: its requests are made one after another
/// by whoever holds it.
#[derive(Debug, Clone)]
pub(crate) struct Connection {
    /// The socket, kept open as long as the streams are used.
    _socket: gio::SocketConnection,
    /// What vaht sends.
    input: gio::InputStream,
    /// What is sent to vaht.
    output: gio::OutputStream,
    /// What was read past the last whole line.
    unread: Rc<RefCell<Vec<u8>>>,
}

impl Connection {
    /// How much is read at a time.
    const READ_BYTES: usize = 16 * 1024;

    /// Connects to the vaht this program runs under, as
    /// [`vaht_ipc::Client::connect_from_environment`] does.
    ///
    /// Connecting to a local socket does not wait, so it is done at once.
    ///
    /// # Errors
    ///
    /// Returns an error if nothing says where vaht is, or nothing listens
    /// there.
    pub(crate) fn open() -> Result<Self, ClientError> {
        let path = vaht_ipc::socket_from_environment()?;
        let address = gio::UnixSocketAddress::new(&path);
        let socket = SocketClientExt::connect(
            &gio::SocketClient::new(),
            &address,
            None::<&gio::Cancellable>,
        )
        .map_err(|error| ClientError::Connect {
            path: path.clone(),
            source: io::Error::other(error),
        })?;
        Ok(Self {
            input: socket.input_stream(),
            output: socket.output_stream(),
            _socket: socket,
            unread: Rc::default(),
        })
    }

    /// Sends `request` and returns vaht's reply.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection fails, or vaht closes it or sends
    /// something that is not a reply.
    pub(crate) async fn request(&self, request: &Request) -> Result<Reply, ClientError> {
        let mut line = serde_json::to_vec(request).map_err(ClientError::Encode)?;
        line.push(b'\n');
        self.output
            .write_all_future(line, glib::Priority::DEFAULT)
            .await
            .map_err(|(_, error)| io_error(error))?;
        let reply = self.read_line().await?;
        serde_json::from_slice(&reply).map_err(ClientError::Decode)
    }

    /// Subscribes to the lists `events` names; [`Connection::next_event`]
    /// then reads them, and nothing but them should be asked here after.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection fails, or vaht refuses.
    pub(crate) async fn subscribe(&self, events: Vec<EventKind>) -> Result<(), ClientError> {
        vaht_ipc::subscribed(self.request(&Request::Subscribe { events }).await?)
    }

    /// Waits for the next list subscribed to.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection fails, or vaht closes it or sends
    /// something that is not an event.
    pub(crate) async fn next_event(&self) -> Result<Event, ClientError> {
        let line = self.read_line().await?;
        serde_json::from_slice(&line).map_err(ClientError::Decode)
    }

    /// Reads one line vaht sent, its newline included.
    ///
    /// A line longer than [`MAX_MESSAGE_BYTES`] is no line vaht sends, and is
    /// refused as [`vaht_ipc::Client`] refuses it.
    async fn read_line(&self) -> Result<Vec<u8>, ClientError> {
        loop {
            {
                let mut unread = self.unread.borrow_mut();
                match unread.iter().position(|byte| *byte == b'\n') {
                    Some(end) if end < MAX_MESSAGE_BYTES => {
                        return Ok(unread.drain(..=end).collect());
                    }
                    None if unread.len() < MAX_MESSAGE_BYTES => {}
                    Some(_) | None => return Err(ClientError::TooLong),
                }
            }
            let read = self
                .input
                .read_bytes_future(Self::READ_BYTES, glib::Priority::DEFAULT)
                .await
                .map_err(io_error)?;
            if read.is_empty() {
                return Err(ClientError::Closed);
            }
            self.unread.borrow_mut().extend_from_slice(&read);
        }
    }
}

/// Returns GIO's `error` as a failure to talk to vaht.
fn io_error(error: glib::Error) -> ClientError {
    ClientError::Io(io::Error::other(error))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::os::unix::net::UnixListener;

    use super::*;

    /// Runs `test` with a connection to a server that answers each line
    /// with `answers`' next one, as written.
    fn with_server(answers: &[&str], test: impl AsyncFnOnce(Connection)) {
        let answers: Vec<String> = answers.iter().map(|&answer| answer.to_owned()).collect();
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let path = directory.path().join("vaht.sock");
        let listener =
            UnixListener::bind(&path).expect("a test's temporary directory takes sockets");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("a connection");
            let mut writer = stream
                .try_clone()
                .expect("a connected socket can be cloned");
            let mut lines = BufReader::new(stream).lines();
            for answer in answers {
                if lines.next().is_none() {
                    return;
                }
                writer
                    .write_all(answer.as_bytes())
                    .expect("a pipe's other end is open while the test writes");
            }
        });
        let address = gio::UnixSocketAddress::new(&path);
        let socket = SocketClientExt::connect(
            &gio::SocketClient::new(),
            &address,
            None::<&gio::Cancellable>,
        )
        .expect("the test's listener is bound");
        let connection = Connection {
            input: socket.input_stream(),
            output: socket.output_stream(),
            _socket: socket,
            unread: Rc::default(),
        };
        glib::MainContext::new().block_on(test(connection));
        server.join().expect("the server ended");
    }

    #[test]
    fn a_request_gets_the_reply_written_back() {
        with_server(&["{\"reply\":\"done\"}\n"], async |connection| {
            let reply = connection
                .request(&Request::ConfigSave { file: None })
                .await;
            assert!(matches!(reply, Ok(Reply::Done {})), "{reply:?}");
        });
    }

    #[test]
    fn two_replies_sent_at_once_are_read_one_each() {
        with_server(
            &[
                "{\"reply\":\"done\"}\n{\"reply\":\"error\",\"code\":\"failed\",\"message\":\"no\"}\n",
            ],
            async |connection| {
                let first = connection
                    .request(&Request::ConfigSave { file: None })
                    .await;
                assert!(matches!(first, Ok(Reply::Done {})), "{first:?}");
                // The second was read with the first; nothing more is sent.
                let line = connection.read_line().await.expect("a line");
                assert_eq!(
                    line,
                    b"{\"reply\":\"error\",\"code\":\"failed\",\"message\":\"no\"}\n"
                );
            },
        );
    }

    #[test]
    fn a_line_longer_than_vaht_sends_is_refused() {
        let long = format!("{}\n", "x".repeat(MAX_MESSAGE_BYTES + 1));
        with_server(&[&long], async |connection| {
            let reply = connection
                .request(&Request::ConfigSave { file: None })
                .await;
            assert!(matches!(reply, Err(ClientError::TooLong)), "{reply:?}");
        });
    }

    #[test]
    fn a_line_too_long_is_refused_though_its_end_was_read_with_it() {
        with_server(&[], async |connection| {
            let mut unread = "x".repeat(MAX_MESSAGE_BYTES).into_bytes();
            unread.push(b'\n');
            connection.unread.replace(unread);
            let line = connection.read_line().await;
            assert!(matches!(line, Err(ClientError::TooLong)), "{line:?}");
        });
    }

    #[test]
    fn a_closed_connection_is_an_error() {
        // The request is read, and the connection closed with no reply.
        with_server(&[""], async |connection| {
            let reply = connection
                .request(&Request::ConfigSave { file: None })
                .await;
            assert!(matches!(reply, Err(ClientError::Closed)), "{reply:?}");
        });
    }
}
