//! Sending files to a phone with KDE Connect (I-22), over the session bus
//! only: KDE's own daemon talks to the phone. Rustphin never starts it.

use std::{collections::HashMap, path::PathBuf};

use zbus::Connection;

/// KDE Connect's daemon.
pub const SERVICE: &str = "org.kde.kdeconnect.daemon";
const PATH: &str = "/modules/kdeconnect";
const SHARE: &str = "org.kde.kdeconnect.device.share";

/// A device that is paired and can be reached now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phone {
    /// KDE Connect's name for it.
    pub id: String,
    /// The user's name for it.
    pub name: String,
}

/// Why nothing was sent.
#[derive(Debug, thiserror::Error)]
pub enum PhoneError {
    /// It went out of reach, or was unpaired, since the menu opened.
    #[error("the device is out of reach")]
    Gone,
    /// KDE Connect refused.
    #[error("KDE Connect did not take the files: {0}")]
    Refused(zbus::Error),
}

impl From<zbus::Error> for PhoneError {
    fn from(error: zbus::Error) -> Self {
        match error {
            zbus::Error::FDO(error) if matches!(*error, zbus::fdo::Error::UnknownObject(_)) => {
                Self::Gone
            }
            zbus::Error::MethodError(name, ..)
                if name.as_str() == "org.freedesktop.DBus.Error.UnknownObject" =>
            {
                Self::Gone
            }
            error => Self::Refused(error),
        }
    }
}

/// The devices to send to, by name; none when KDE Connect does not run. Call
/// off the UI thread: it waits for the bus.
pub fn list() -> Vec<Phone> {
    zbus::block_on(async {
        let connection = Connection::session().await.ok()?;
        // A call would start the daemon.
        let bus = zbus::fdo::DBusProxy::new(&connection).await.ok()?;
        let runs = bus.name_has_owner(SERVICE.try_into().ok()?).await.ok()?;
        if !runs {
            return None;
        }
        listed(&connection, SERVICE).await.ok()
    })
    .unwrap_or_default()
}

async fn listed(connection: &Connection, service: &str) -> zbus::Result<Vec<Phone>> {
    let reply = connection
        .call_method(
            Some(service),
            PATH,
            Some(SERVICE),
            "deviceNames",
            // Only those that can be reached, only those that are paired.
            &(true, true),
        )
        .await?;
    let names: HashMap<String, String> = reply.body().deserialize()?;
    let mut phones: Vec<Phone> = names
        .into_iter()
        .map(|(id, name)| Phone { id, name })
        .collect();
    phones.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Ok(phones)
}

/// Asks KDE Connect to send `files` to `phone`. Call off the UI thread.
pub fn send(phone: &Phone, files: &[PathBuf]) -> Result<(), PhoneError> {
    zbus::block_on(async {
        let connection = Connection::session().await?;
        share(&connection, SERVICE, phone, files).await
    })
}

async fn share(
    connection: &Connection,
    service: &str,
    phone: &Phone,
    files: &[PathBuf],
) -> Result<(), PhoneError> {
    let urls: Vec<String> = files
        .iter()
        .map(|file| crate::uri::file_uri(file))
        .collect();
    connection
        .call_method(
            Some(service),
            format!("{PATH}/devices/{}/share", phone.id),
            Some(SHARE),
            "shareUrls",
            &(urls,),
        )
        .await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use zbus::interface;

    use super::*;

    struct Daemon;

    #[interface(name = "org.kde.kdeconnect.daemon")]
    impl Daemon {
        #[zbus(name = "deviceNames")]
        fn device_names(&self, reachable: bool, paired: bool) -> HashMap<String, String> {
            assert!(reachable && paired);
            let names = [("b2", "Tablet"), ("a1", "Phone")];
            names.map(|(id, name)| (id.into(), name.into())).into()
        }
    }

    struct Share(flume::Sender<Vec<String>>);

    #[interface(name = "org.kde.kdeconnect.device.share")]
    impl Share {
        #[zbus(name = "shareUrls")]
        fn share_urls(&self, urls: Vec<String>) {
            self.0.send(urls).unwrap();
        }
    }

    #[test]
    fn files_go_as_urls_to_the_chosen_phone() {
        let (sent, got) = flume::unbounded();
        let (_server, client) = crate::bus::pair(
            move |server| {
                server
                    .serve_at(PATH, Daemon)
                    .serve_at(format!("{PATH}/devices/a1/share"), Share(sent))
            },
            |client| client,
        );
        let phones = zbus::block_on(listed(&client, SERVICE)).unwrap();
        let names: Vec<_> = phones.iter().map(|phone| phone.name.as_str()).collect();
        assert_eq!(names, ["Phone", "Tablet"]);
        let files = [PathBuf::from("/a/b c.txt"), PathBuf::from("/a/é")];
        zbus::block_on(share(&client, SERVICE, &phones[0], &files)).unwrap();
        assert_eq!(
            got.recv().unwrap(),
            ["file:///a/b%20c.txt", "file:///a/%C3%A9"]
        );
        let gone = zbus::block_on(share(&client, SERVICE, &phones[1], &files));
        assert!(matches!(gone, Err(PhoneError::Gone)), "{gone:?}");
    }
}
