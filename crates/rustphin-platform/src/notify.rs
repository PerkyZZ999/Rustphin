//! Desktop notifications over the session bus (W-287).

use std::collections::HashMap;

use zbus::{Connection, Proxy, Variant};

/// The desktop's notification service.
pub const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// Why the desktop showed no notification.
#[derive(Debug, thiserror::Error)]
#[error("the desktop shows no notifications: {0}")]
pub struct NotifyError(#[from] zbus::Error);

/// Shows `summary` and `body` as a notification of Rustphin. Call off the UI
/// thread: it waits for the bus.
pub fn show(summary: &str, body: &str) -> Result<(), NotifyError> {
    zbus::block_on(async {
        let connection = Connection::session().await?;
        send(&connection, SERVICE, summary, body).await
    })
}

/// [`show`] over `connection`, by the owner of `service`.
pub fn show_over(
    connection: &Connection,
    service: &str,
    summary: &str,
    body: &str,
) -> Result<(), NotifyError> {
    zbus::block_on(send(connection, service, summary, body))
}

async fn send(
    connection: &Connection,
    service: &str,
    summary: &str,
    body: &str,
) -> Result<(), NotifyError> {
    let proxy = Proxy::new(connection, service.to_owned(), PATH, SERVICE).await?;
    // Plasma lists the application under this name in its notification
    // settings, where the user can turn it off.
    let hints = HashMap::from([("desktop-entry", Variant::from("rustphin"))]);
    let actions: &[&str] = &[];
    // The body can hold markup: a file name must not become any.
    let body = body
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let _: u32 = proxy
        .call(
            "Notify",
            &(
                "Rustphin", 0_u32, "rustphin", summary, body, actions, hints, -1_i32,
            ),
        )
        .await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use zbus::{OwnedVariant, interface};

    use super::*;

    /// A desktop that passes on what it is asked to show.
    struct Desktop(flume::Sender<(String, String, String)>);

    #[interface(name = "org.freedesktop.Notifications")]
    impl Desktop {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &self,
            _app: String,
            _replaces: u32,
            _icon: String,
            summary: String,
            body: String,
            _actions: Vec<String>,
            hints: HashMap<String, OwnedVariant>,
            _timeout: i32,
        ) -> u32 {
            let entry = String::try_from(hints["desktop-entry"].clone()).unwrap();
            let _ = self.0.send((summary, body, entry));
            1
        }
    }

    #[test]
    fn a_notification_carries_its_words_as_text_and_rustphin_s_name() {
        let (shown, asked) = flume::unbounded();
        let (_server, client) =
            crate::bus::pair(move |server| server.serve_at(PATH, Desktop(shown)), |c| c);
        show_over(&client, SERVICE, "Copied 3 items.", "a <b> & c").unwrap();
        assert_eq!(
            asked.recv_timeout(Duration::from_secs(5)).unwrap(),
            (
                "Copied 3 items.".to_owned(),
                "a &lt;b&gt; &amp; c".to_owned(),
                "rustphin".to_owned()
            )
        );
    }

    #[test]
    fn a_desktop_without_notifications_is_an_error_not_a_hang() {
        let (shown, asked) = flume::unbounded();
        let (_server, client) = crate::bus::pair(
            |server| server.serve_at("/elsewhere", Desktop(shown)),
            |c| c,
        );
        assert!(show_over(&client, SERVICE, "Copied.", "").is_err());
        assert!(asked.try_recv().is_err());
    }
}
