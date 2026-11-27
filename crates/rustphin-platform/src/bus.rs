//! What every D-Bus client and service here shares since zbus 6 (W-212).
//!
//! zbus 6 has no blocking API: synchronous code runs each call, or a
//! connection's build, inside [`zbus::block_on`]. A connection outlives that
//! call: its runtime (zruntime) starts a helper thread of its own for work
//! left running once `block_on` returns, so a service keeps answering and a
//! signal stream keeps filling while no thread here waits on it. Never call
//! `block_on` inside a served method: zbus panics there.

/// The name and message of an error reply, however zbus files it: zbus 6
/// gives the standard `org.freedesktop.DBus.Error.*` replies as
/// [`zbus::Error::FDO`] and others as [`zbus::Error::MethodError`].
pub fn reply_error(error: &zbus::Error) -> Option<(String, String)> {
    match error {
        zbus::Error::MethodError(name, message, _) => {
            Some((name.to_string(), message.clone().unwrap_or_default()))
        }
        zbus::Error::FDO(error) => Some((
            zbus::DBusError::name(error.as_ref()).to_string(),
            zbus::DBusError::description(error.as_ref())
                .unwrap_or_default()
                .to_owned(),
        )),
        _ => None,
    }
}

/// Both ends of a private connection, built at once (each end's handshake
/// waits for the other's): `serve` sets up the server's end, `client` the
/// client's.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub fn pair(
    serve: impl FnOnce(zbus::connection::Builder<'static>) -> zbus::connection::Builder<'static>
    + Send
    + 'static,
    client: impl FnOnce(zbus::connection::Builder<'static>) -> zbus::connection::Builder<'static>
    + Send
    + 'static,
) -> (zbus::Connection, zbus::Connection) {
    let (theirs, ours) = std::os::unix::net::UnixStream::pair().unwrap();
    let guid = zbus::Guid::generate();
    let server = std::thread::spawn(move || {
        zbus::block_on(
            serve(
                zbus::connection::Builder::unix_stream(theirs)
                    .server(guid)
                    .p2p(),
            )
            .build(),
        )
        .unwrap()
    });
    let client =
        zbus::block_on(client(zbus::connection::Builder::unix_stream(ours).p2p()).build()).unwrap();
    (server.join().unwrap(), client)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Passes on each note it is sent.
    struct Notes(flume::Sender<String>);

    #[zbus::interface(name = "org.rustphin.Notes")]
    impl Notes {
        fn note(&self, words: String) {
            let _ = self.0.send(words);
        }
    }

    /// A service takes calls while no thread here is inside `block_on`, as
    /// when another program calls Rustphin: zruntime's own helper thread
    /// drives it then. Were that to change, every service here would go deaf.
    #[test]
    fn a_service_is_served_while_nobody_here_waits_on_it() {
        let (notes, noted) = flume::unbounded();
        let (_server, client) = pair(
            move |server| server.serve_at("/notes", Notes(notes)),
            |client| client,
        );
        for words in ["one", "two"] {
            zbus::block_on(async {
                zbus::Proxy::new(&client, "org.rustphin.Test", "/notes", "org.rustphin.Notes")
                    .await?
                    .call_noreply("Note", &(words,))
                    .await
            })
            .unwrap();
            // Waited for outside `block_on`: only zruntime's helper runs.
            let got = noted.recv_timeout(std::time::Duration::from_secs(10));
            assert_eq!(got.as_deref(), Ok(words));
        }
    }
}
