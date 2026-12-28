//! Telling what started vaht that it is ready for clients.
//!
//! It is systemd's way: a program that starts another gives it a datagram
//! socket in `$NOTIFY_SOCKET`, and is sent `READY=1`. vaht also says which
//! Wayland socket is its own, for one that starts clients of it (`vaht
//! nested`).

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::{SocketAddr, UnixDatagram};

/// The variable naming the socket to tell. It is meant for vaht alone, so the
/// programs vaht starts do not get it.
pub const VARIABLE: &str = "NOTIFY_SOCKET";

/// What precedes the Wayland socket's name in the message, on a line of its
/// own.
pub const DISPLAY_FIELD: &str = "X_VAHT_DISPLAY=";

/// Tells what started vaht, if it asked, that clients can connect to the
/// Wayland socket `display`.
pub(crate) fn announce(display: &OsStr) {
    let Some(socket) = std::env::var_os(VARIABLE) else {
        return;
    };
    if let Err(error) = send(&socket, display) {
        tracing::warn!(
            error = &error as &dyn std::error::Error,
            ?socket,
            "what started vaht could not be told that it is ready"
        );
    }
}

/// Sends the socket named `address` that vaht is ready on `display`.
///
/// # Errors
///
/// Returns an error if nothing takes it there.
fn send(address: &OsStr, display: &OsStr) -> io::Result<()> {
    // An address that begins with @ is in no directory.
    let address = match address.as_bytes().strip_prefix(b"@") {
        Some(name) => SocketAddr::from_abstract_name(name)?,
        None => SocketAddr::from_pathname(address)?,
    };
    let mut message = OsString::from("READY=1\n");
    message.push(DISPLAY_FIELD);
    message.push(display);
    UnixDatagram::unbound()?.send_to_addr(message.as_bytes(), &address)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is sent for `wayland-7`.
    const MESSAGE: &[u8] = b"READY=1\nX_VAHT_DISPLAY=wayland-7";

    /// Checks that `socket` was sent what it should be.
    fn assert_told(socket: &UnixDatagram) {
        let mut received = [0; 256];
        let length = socket.recv(&mut received).expect("a message waits");
        assert_eq!(&received[..length], MESSAGE);
    }

    #[test]
    fn a_socket_in_a_directory_is_told() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("notify");
        let socket = UnixDatagram::bind(&path).expect("a socket of the test's own");
        send(path.as_os_str(), OsStr::new("wayland-7")).expect("it listens");
        assert_told(&socket);
    }

    #[test]
    fn a_socket_in_no_directory_is_told() {
        let name = format!("vaht-readiness-test-{}", std::process::id());
        let address = SocketAddr::from_abstract_name(&name).expect("a short name");
        let socket = UnixDatagram::bind_addr(&address).expect("a socket of the test's own");
        send(OsStr::new(&format!("@{name}")), OsStr::new("wayland-7")).expect("it listens");
        assert_told(&socket);
    }

    #[test]
    fn a_socket_that_is_not_there_is_an_error() {
        assert!(send(OsStr::new("/nonexistent/notify"), OsStr::new("wayland-7")).is_err());
    }
}
