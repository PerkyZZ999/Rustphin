//! Storage volumes, through the UDisks2 service on the system bus: listing,
//! mounting, unmounting and powering off, and noticing when they change.
//!
//! Calls block until the service answers; callers run them off the UI thread.

use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    thread,
};

use zbus::{
    MessageStream, ObjectPath, OwnedObjectPath, OwnedVariant as OwnedValue, Variant as Value,
    fdo::ObjectManagerProxy,
};

const SERVICE: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const LOOP: &str = "org.freedesktop.UDisks2.Loop";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";

/// A volume that holds a filesystem, or an encrypted container (LUKS) that is
/// locked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// The service's name for it; stable while it is plugged in.
    pub id: String,
    /// Its label, when it has one.
    pub label: Option<String>,
    /// Where it is mounted, when it is.
    pub mount_point: Option<PathBuf>,
    /// Its size in bytes.
    pub size: u64,
    /// Whether it sits on a drive that can be unplugged or whose medium can
    /// be taken out.
    pub removable: bool,
    /// The drive it sits on, when that drive can be powered off for safe removal.
    pub power_off: Option<String>,
    /// The filesystem's type as the service names it (`btrfs`, `vfat`,
    /// `exfat`), when known.
    pub filesystem: Option<String>,
    /// Whether the volume is unlocked from an encrypted container (LUKS).
    pub encrypted: bool,
    /// The encrypted container that this volume comes from, once unlocked.
    pub container: Option<String>,
    /// It is a locked container: a passphrase is needed to mount it (I-04).
    pub locked: bool,
    /// What else the service says about it, for its Properties (W-153).
    pub details: DriveDetails,
}

/// What the device service says about a volume and its drive beyond what
/// its card shows, for its Properties (W-153).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DriveDetails {
    /// The device file (`/dev/sdb1`), when known.
    pub device_file: Option<PathBuf>,
    /// The filesystem's UUID, when it has one.
    pub uuid: Option<String>,
    /// Whether the volume can only be read.
    pub read_only: bool,
    /// The drive's maker and model ("Samsung SSD 980"), when known.
    pub model: Option<String>,
    /// How the drive is connected, as the service names it (`usb`, `sdio`,
    /// `ieee1394`); none for a drive inside the machine.
    pub connection: Option<String>,
    /// Whether the drive spins (`Some(true)`, a hard disk) or not
    /// (`Some(false)`, solid state); none when the service does not say.
    pub rotational: Option<bool>,
}

impl Device {
    /// Whether the drive can be powered off once this volume is unmounted.
    pub fn can_power_off(&self) -> bool {
        self.power_off.is_some()
    }
}

/// Why a device request failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeviceError {
    /// Something still uses the volume: an open file, a terminal inside it.
    #[error("it is still in use ({0})")]
    Busy(String),
    /// The user may not do this, or dismissed the password prompt.
    #[error("permission was not given ({0})")]
    NotAuthorized(String),
    /// The passphrase does not open the encrypted volume.
    #[error("the passphrase is not right")]
    WrongPassphrase,
    /// The service refused for another reason, or cannot be reached.
    #[error("{0}")]
    Other(String),
}

impl From<zbus::Error> for DeviceError {
    fn from(error: zbus::Error) -> Self {
        let Some((name, message)) = crate::bus::reply_error(&error) else {
            return Self::Other(error.to_string());
        };
        let message = if message.is_empty() {
            name.clone()
        } else {
            message
        };
        match name.rsplit('.').next() {
            Some("DeviceBusy") => Self::Busy(message),
            Some("NotAuthorized" | "NotAuthorizedCanObtain" | "NotAuthorizedDismissed") => {
                Self::NotAuthorized(message)
            }
            _ => Self::Other(message),
        }
    }
}

/// Stops a device watch when dropped.
pub type WatchGuard = Box<dyn Send>;

/// The storage devices of this machine.
pub trait Devices: Send + Sync {
    /// The volumes that hold a filesystem, fixed ones first, then by label.
    fn list(&self) -> Result<Vec<Device>, DeviceError>;

    /// Mounts the volume and returns where.
    fn mount(&self, device: &Device) -> Result<PathBuf, DeviceError>;

    /// Unlocks the encrypted volume, mounts it and returns where. Fails with
    /// [`DeviceError::WrongPassphrase`] when the passphrase is another one.
    fn unlock(&self, device: &Device, passphrase: &str) -> Result<PathBuf, DeviceError>;

    /// Unmounts the volume, and locks the container it comes from. Fails with [`DeviceError::Busy`] while it is in use.
    fn unmount(&self, device: &Device) -> Result<(), DeviceError>;

    /// Powers off the drive of an unmounted volume so it can be unplugged.
    fn power_off(&self, device: &Device) -> Result<(), DeviceError>;

    /// Calls `on_change` from another thread whenever a device appears,
    /// disappears or changes, for as long as the connection lives.
    fn watch(&self, on_change: Box<dyn Fn() + Send>) -> Result<(), DeviceError>;
}

/// A system without a device service: no volumes.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoDevices;

impl Devices for NoDevices {
    fn list(&self) -> Result<Vec<Device>, DeviceError> {
        Ok(Vec::new())
    }

    fn mount(&self, _: &Device) -> Result<PathBuf, DeviceError> {
        Err(DeviceError::Other(
            "no device service is available".to_owned(),
        ))
    }

    fn unlock(&self, _: &Device, _: &str) -> Result<PathBuf, DeviceError> {
        Err(DeviceError::Other(
            "the device service is not available".to_owned(),
        ))
    }

    fn unmount(&self, _: &Device) -> Result<(), DeviceError> {
        Err(DeviceError::Other(
            "no device service is available".to_owned(),
        ))
    }

    fn power_off(&self, _: &Device) -> Result<(), DeviceError> {
        Err(DeviceError::Other(
            "no device service is available".to_owned(),
        ))
    }

    fn watch(&self, _: Box<dyn Fn() + Send>) -> Result<(), DeviceError> {
        Ok(())
    }
}

/// The UDisks2 service.
pub struct UDisks2 {
    connection: zbus::Connection,
}

type Properties = HashMap<String, OwnedValue>;

fn text(properties: &Properties, name: &str) -> Option<String> {
    let value = properties.get(name)?;
    <&str>::try_from(value)
        .ok()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// An object path property, unless it is empty or "/" (the service's "none").
fn object_path(properties: &Properties, name: &str) -> Option<String> {
    properties
        .get(name)
        .and_then(|value| match &**value {
            Value::ObjectPath(path) => Some(path.to_string()),
            _ => None,
        })
        .filter(|path| !path.is_empty() && path != "/")
}

/// A path property sent as bytes ending in a NUL, as the service sends
/// device files and mount points.
fn bytes_path(properties: &Properties, name: &str) -> Option<PathBuf> {
    let mut bytes = Vec::<u8>::try_from(properties.get(name)?.try_clone().ok()?).ok()?;
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    let path = PathBuf::from(OsString::from_vec(bytes));
    path.is_absolute().then_some(path)
}

/// The details of a volume from its block and drive properties.
fn details(block: &Properties, drive: Option<&Properties>) -> DriveDetails {
    let model = drive.and_then(|drive| {
        let parts: Vec<String> = ["Vendor", "Model"]
            .iter()
            .filter_map(|name| text(drive, name))
            .map(|part| part.trim().to_owned())
            .filter(|part| !part.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    });
    DriveDetails {
        device_file: bytes_path(block, "PreferredDevice").or_else(|| bytes_path(block, "Device")),
        uuid: text(block, "IdUUID"),
        read_only: flag(block, "ReadOnly"),
        model,
        connection: drive.and_then(|drive| text(drive, "ConnectionBus")),
        // 0 is a drive that does not spin; -1 one that spins at a rate
        // it does not tell.
        rotational: drive
            .and_then(|drive| drive.get("RotationRate"))
            .and_then(|value| i32::try_from(value).ok())
            .map(|rate| rate != 0),
    }
}

fn flag(properties: &Properties, name: &str) -> bool {
    properties
        .get(name)
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or(false)
}

impl UDisks2 {
    /// Connects to the service on the system bus.
    pub fn connect() -> Result<Self, DeviceError> {
        Ok(Self::on(zbus::block_on(async {
            zbus::Connection::system().await
        })?))
    }

    /// Uses the service reachable over `connection`.
    pub fn on(connection: zbus::Connection) -> Self {
        Self { connection }
    }

    /// Calls a method that takes only the usual empty options.
    fn call(
        &self,
        path: &str,
        interface: &str,
        method: &str,
    ) -> Result<zbus::Message, DeviceError> {
        let no_options: HashMap<&str, Value<'_>> = HashMap::new();
        Ok(zbus::block_on(self.connection.call_method(
            Some(SERVICE),
            path,
            Some(interface),
            method,
            &(no_options,),
        ))?)
    }
}

impl Devices for UDisks2 {
    fn list(&self) -> Result<Vec<Device>, DeviceError> {
        let objects = zbus::block_on(async {
            ObjectManagerProxy::builder(&self.connection)
                .destination(SERVICE)
                .path(ROOT)
                .build()
                .await?
                .get_managed_objects()
                .await
                .map_err(zbus::Error::from)
        })?;
        let interface = |path: &str, name: &str| -> Option<&Properties> {
            let path = ObjectPath::try_from(path).ok()?;
            objects
                .get(&OwnedObjectPath::from(path))?
                .iter()
                .find(|(interface, _)| interface.as_str() == name)
                .map(|(_, properties)| properties)
        };

        let mut devices = Vec::new();
        for (path, interfaces) in &objects {
            let has = |name: &str| {
                interfaces
                    .keys()
                    .any(|interface| interface.as_str() == name)
            };
            // Disk images set up as loop devices are not places to browse.
            let locked = interface(path.as_str(), ENCRYPTED)
                .is_some_and(|container| object_path(container, "CleartextDevice").is_none());
            if !(has(FILESYSTEM) || locked) || has(LOOP) {
                continue;
            }
            let Some(block) = interface(path.as_str(), BLOCK) else {
                continue;
            };
            if flag(block, "HintIgnore") {
                continue;
            }
            let container = object_path(block, "CryptoBackingDevice");
            // An unlocked volume has no drive of its own: its container has.
            let drive_path = object_path(block, "Drive").or_else(|| {
                let container = interface(container.as_deref()?, BLOCK)?;
                object_path(container, "Drive")
            });
            let drive = drive_path
                .as_deref()
                .and_then(|path| interface(path, DRIVE));
            // Mount points are byte strings ending in a NUL.
            let mount_point = interface(path.as_str(), FILESYSTEM)
                .and_then(|filesystem| filesystem.get("MountPoints"))
                .and_then(|value| Vec::<Vec<u8>>::try_from(value.try_clone().ok()?).ok())
                .and_then(|points| points.into_iter().next())
                .map(|mut bytes| {
                    while bytes.last() == Some(&0) {
                        bytes.pop();
                    }
                    PathBuf::from(OsString::from_vec(bytes))
                })
                .filter(|path| path.is_absolute());
            devices.push(Device {
                id: path.to_string(),
                label: text(block, "IdLabel").or_else(|| text(block, "HintName")),
                mount_point,
                size: block
                    .get("Size")
                    .and_then(|value| u64::try_from(value).ok())
                    .unwrap_or(0),
                removable: drive
                    .is_some_and(|drive| flag(drive, "Removable") || flag(drive, "MediaRemovable")),
                power_off: drive_path
                    .filter(|_| drive.is_some_and(|drive| flag(drive, "CanPowerOff"))),
                // A container's type is the encryption's.
                filesystem: text(block, "IdType").filter(|_| !locked),
                encrypted: locked || container.is_some(),
                container,
                locked,
                details: details(block, drive),
            });
        }
        devices.sort_by(|a, b| (a.removable, &a.label, &a.id).cmp(&(b.removable, &b.label, &b.id)));
        Ok(devices)
    }

    fn mount(&self, device: &Device) -> Result<PathBuf, DeviceError> {
        let reply = self.call(&device.id, FILESYSTEM, "Mount")?;
        let path: String = reply.body().deserialize()?;
        Ok(PathBuf::from(path))
    }

    fn unlock(&self, device: &Device, passphrase: &str) -> Result<PathBuf, DeviceError> {
        let no_options: HashMap<&str, Value<'_>> = HashMap::new();
        let reply = zbus::block_on(self.connection.call_method(
            Some(SERVICE),
            device.id.as_str(),
            Some(ENCRYPTED),
            "Unlock",
            &(passphrase, no_options),
        ))
        .map_err(|error| match DeviceError::from(error) {
            // The service has no error of its own for it, only words.
            DeviceError::Other(words) if words.to_lowercase().contains("passphrase") => {
                DeviceError::WrongPassphrase
            }
            error => error,
        })?;
        let volume: OwnedObjectPath = reply.body().deserialize()?;
        let mounted = self.call(volume.as_str(), FILESYSTEM, "Mount");
        // Left open, it would show nowhere, and no second try could unlock it.
        if mounted.is_err()
            && let Err(error) = self.call(&device.id, ENCRYPTED, "Lock")
        {
            eprintln!("rustphin: an encrypted volume stays unlocked: {error}");
        }
        let reply = mounted.map_err(|error| match error {
            DeviceError::Other(words) if words.contains(FILESYSTEM) => {
                DeviceError::Other("there is nothing in it that can be opened".to_owned())
            }
            error => error,
        })?;
        let path: String = reply.body().deserialize()?;
        Ok(PathBuf::from(path))
    }

    fn unmount(&self, device: &Device) -> Result<(), DeviceError> {
        self.call(&device.id, FILESYSTEM, "Unmount")?;
        if let Some(container) = &device.container
            && let Err(error) = self.call(container, ENCRYPTED, "Lock")
        {
            // Another volume in it can be in use: this one is unmounted.
            eprintln!("rustphin: an encrypted volume stays unlocked: {error}");
        }
        Ok(())
    }

    fn power_off(&self, device: &Device) -> Result<(), DeviceError> {
        let Some(drive) = &device.power_off else {
            return Err(DeviceError::Other(
                "this drive cannot be powered off".to_owned(),
            ));
        };
        self.call(drive, DRIVE, "PowerOff").map(drop)
    }

    fn watch(&self, on_change: Box<dyn Fn() + Send>) -> Result<(), DeviceError> {
        // Objects appearing and disappearing, and their properties changing
        // (a volume being mounted elsewhere), all arrive as signals below the
        // service's root.
        let rule = format!("type='signal',path_namespace='{ROOT}'");
        let signals = zbus::block_on(MessageStream::for_match_rule(
            rule.as_str(),
            &self.connection,
            None,
        ))?;
        thread::Builder::new()
            .name("rustphin-devices".to_owned())
            .spawn(move || {
                use zbus::export::futures_core::Stream;
                let mut signals = std::pin::pin!(signals);
                zbus::block_on(async {
                    while let Some(Ok(_)) =
                        std::future::poll_fn(|cx| signals.as_mut().poll_next(cx)).await
                    {
                        on_change();
                    }
                });
            })
            .map_err(|error| DeviceError::Other(error.to_string()))?;
        Ok(())
    }
}

/// How full the filesystem mounted at `mount_point` is: its size and the
/// space still free for the user, in bytes.
pub fn usage(mount_point: &Path) -> Option<(u64, u64)> {
    let stat = rustix::fs::statvfs(mount_point).ok()?;
    let total = stat.f_blocks.checked_mul(stat.f_frsize)?;
    let free = stat.f_bavail.checked_mul(stat.f_frsize)?;
    (total > 0).then_some((total, free.min(total)))
}

/// Whether the user may make entries in the folder `dir`, as the kernel
/// judges it now (permissions, a read-only mount). Blocking on a slow
/// filesystem: call from a background thread.
pub fn can_write(dir: &Path) -> bool {
    rustix::fs::access(
        dir,
        rustix::fs::Access::WRITE_OK | rustix::fs::Access::EXEC_OK,
    )
    .is_ok()
}

/// Where the filesystem holding `path` is mounted, from the kernel's
/// mount table. Blocking: call from a background thread.
pub fn mount_point_of(path: &Path) -> Option<PathBuf> {
    // Mount points are bytes: one outside UTF-8 must not hide the others.
    let table = std::fs::read("/proc/self/mountinfo").ok()?;
    mount_point_in(&table, path)
}

/// The deepest mount point in a `mountinfo` table that holds `path`.
fn mount_point_in(table: &[u8], path: &Path) -> Option<PathBuf> {
    crate::trash::mount_points(table)
        .into_iter()
        .filter(|mount| path.starts_with(mount))
        .max_by_key(|mount| mount.components().count())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{
        ffi::OsString,
        os::unix::ffi::OsStringExt,
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    use zbus::{fdo::ObjectManager, interface};

    use super::*;

    #[derive(Debug, zbus::DBusError)]
    #[zbus(prefix = "org.freedesktop.UDisks2.Error")]
    enum MockError {
        #[zbus(error)]
        ZBus(zbus::Error),
        DeviceBusy(String),
        NotAuthorizedDismissed(String),
        Failed(String),
    }

    /// A locked container, whose passphrase is "sesame".
    struct MockEncrypted {
        cleartext: Arc<Mutex<Option<String>>>,
    }

    #[interface(name = "org.freedesktop.UDisks2.Encrypted")]
    impl MockEncrypted {
        #[zbus(property)]
        fn cleartext_device(&self) -> OwnedObjectPath {
            let path = self.cleartext.lock().unwrap().clone();
            ObjectPath::try_from(path.unwrap_or("/".into()))
                .unwrap()
                .into()
        }

        fn unlock(
            &self,
            passphrase: &str,
            _options: HashMap<String, OwnedValue>,
        ) -> Result<OwnedObjectPath, MockError> {
            if passphrase == "of an empty volume" {
                let path = format!("{ROOT}/block_devices/empty");
                *self.cleartext.lock().unwrap() = Some(path.clone());
                return Ok(ObjectPath::try_from(path).unwrap().into());
            }
            if passphrase != "sesame" {
                let words =
                    "Error unlocking /dev/sdc1: Failed to activate device: Incorrect passphrase";
                return Err(MockError::Failed(words.into()));
            }
            let path = format!("{ROOT}/block_devices/sdb1");
            *self.cleartext.lock().unwrap() = Some(path.clone());
            Ok(ObjectPath::try_from(path).unwrap().into())
        }

        fn lock(&self, _options: HashMap<String, OwnedValue>) {
            *self.cleartext.lock().unwrap() = None;
        }
    }

    struct MockBlock {
        label: &'static str,
        hint_name: &'static str,
        size: u64,
        drive: &'static str,
        ignore: bool,
        id_type: &'static str,
        crypto_backing: &'static str,
        device: &'static str,
        uuid: &'static str,
        read_only: bool,
    }

    #[interface(name = "org.freedesktop.UDisks2.Block")]
    impl MockBlock {
        #[zbus(property)]
        fn id_label(&self) -> String {
            self.label.to_owned()
        }
        #[zbus(property)]
        fn hint_name(&self) -> String {
            self.hint_name.to_owned()
        }
        #[zbus(property)]
        fn size(&self) -> u64 {
            self.size
        }
        #[zbus(property)]
        fn drive(&self) -> OwnedObjectPath {
            ObjectPath::try_from(self.drive).unwrap().into()
        }
        #[zbus(property)]
        fn hint_ignore(&self) -> bool {
            self.ignore
        }
        #[zbus(property)]
        fn id_type(&self) -> String {
            self.id_type.to_owned()
        }
        #[zbus(property)]
        fn crypto_backing_device(&self) -> OwnedObjectPath {
            ObjectPath::try_from(self.crypto_backing).unwrap().into()
        }
        #[zbus(property)]
        fn preferred_device(&self) -> Vec<u8> {
            [self.device.as_bytes(), b"\0"].concat()
        }
        #[zbus(property, name = "IdUUID")]
        fn id_uuid(&self) -> String {
            self.uuid.to_owned()
        }
        #[zbus(property)]
        fn read_only(&self) -> bool {
            self.read_only
        }
    }

    /// Shared with the test, to see and steer what the mock does.
    #[derive(Default)]
    struct Volume {
        mounted_at: Option<String>,
        busy: bool,
        locked: bool,
    }

    struct MockFilesystem(Arc<Mutex<Volume>>);

    #[interface(name = "org.freedesktop.UDisks2.Filesystem")]
    impl MockFilesystem {
        #[zbus(property)]
        fn mount_points(&self) -> Vec<Vec<u8>> {
            self.0
                .lock()
                .unwrap()
                .mounted_at
                .iter()
                .map(|path| [path.as_bytes(), b"\0"].concat())
                .collect()
        }

        fn mount(&self, _options: HashMap<String, OwnedValue>) -> Result<String, MockError> {
            let mut volume = self.0.lock().unwrap();
            if volume.locked {
                return Err(MockError::NotAuthorizedDismissed("dismissed".into()));
            }
            volume.mounted_at = Some("/run/media/u/STICK".into());
            Ok("/run/media/u/STICK".into())
        }

        fn unmount(&self, _options: HashMap<String, OwnedValue>) -> Result<(), MockError> {
            let mut volume = self.0.lock().unwrap();
            if volume.busy {
                return Err(MockError::DeviceBusy("target is busy".into()));
            }
            volume.mounted_at = None;
            Ok(())
        }
    }

    struct MockLoop;

    #[interface(name = "org.freedesktop.UDisks2.Loop")]
    impl MockLoop {
        #[zbus(property)]
        fn backing_file(&self) -> Vec<u8> {
            b"/image.iso\0".to_vec()
        }
    }

    struct MockDrive {
        removable: bool,
        can_power_off: bool,
        powered_off: Arc<Mutex<bool>>,
        vendor: &'static str,
        model: &'static str,
        bus: &'static str,
        rotation: i32,
    }

    #[interface(name = "org.freedesktop.UDisks2.Drive")]
    impl MockDrive {
        #[zbus(property)]
        fn removable(&self) -> bool {
            self.removable
        }
        #[zbus(property)]
        fn media_removable(&self) -> bool {
            false
        }
        #[zbus(property)]
        fn can_power_off(&self) -> bool {
            self.can_power_off
        }
        #[zbus(property)]
        fn vendor(&self) -> String {
            self.vendor.to_owned()
        }
        #[zbus(property)]
        fn model(&self) -> String {
            self.model.to_owned()
        }
        #[zbus(property)]
        fn connection_bus(&self) -> String {
            self.bus.to_owned()
        }
        #[zbus(property)]
        fn rotation_rate(&self) -> i32 {
            self.rotation
        }
        fn power_off(&self, _options: HashMap<String, OwnedValue>) {
            *self.powered_off.lock().unwrap() = true;
        }
    }

    /// A pretend UDisks2 with an internal disk, a USB stick, a volume to
    /// ignore and a disk image, reached over a private connection.
    struct Mock {
        service: zbus::Connection,
        client: UDisks2,
        stick: Arc<Mutex<Volume>>,
        powered_off: Arc<Mutex<bool>>,
    }

    fn fs(volume: &Arc<Mutex<Volume>>) -> MockFilesystem {
        MockFilesystem(Arc::clone(volume))
    }

    fn mock() -> Mock {
        let stick = Arc::new(Mutex::new(Volume::default()));
        let internal = Arc::new(Mutex::new(Volume {
            mounted_at: Some("/mnt/data".into()),
            ..Volume::default()
        }));
        let powered_off = Arc::new(Mutex::new(false));
        let block = |label, hint_name, drive, ignore| MockBlock {
            label,
            hint_name,
            size: 64_000_000_000,
            drive,
            ignore,
            id_type: "",
            crypto_backing: "/",
            device: "",
            uuid: "",
            read_only: false,
        };
        let (served_stick, served_power) = (Arc::clone(&stick), Arc::clone(&powered_off));
        let serve = move |server: zbus::connection::Builder<'static>| {
            server
                .serve_at(ROOT, ObjectManager)
                .serve_at(
                    format!("{ROOT}/block_devices/sdb1"),
                    MockBlock {
                        id_type: "exfat",
                        device: "/dev/sdb1",
                        uuid: "1A2B-3C4D",
                        read_only: true,
                        ..block("STICK", "", "/org/freedesktop/UDisks2/drives/usb", false)
                    },
                )
                .serve_at(format!("{ROOT}/block_devices/sdb1"), fs(&served_stick))
                // The cleartext side of an unlocked LUKS container on sda2.
                .serve_at(
                    format!("{ROOT}/block_devices/dm_2d0"),
                    MockBlock {
                        id_type: "btrfs",
                        crypto_backing: "/org/freedesktop/UDisks2/block_devices/sda2",
                        ..block("", "Data", "/org/freedesktop/UDisks2/drives/ssd", false)
                    },
                )
                .serve_at(format!("{ROOT}/block_devices/dm_2d0"), fs(&internal))
                .serve_at(
                    format!("{ROOT}/block_devices/sda1"),
                    block("EFI", "", "/org/freedesktop/UDisks2/drives/ssd", true),
                )
                .serve_at(format!("{ROOT}/block_devices/sda1"), fs(&Arc::default()))
                .serve_at(
                    format!("{ROOT}/block_devices/loop0"),
                    block("image", "", "/", false),
                )
                .serve_at(format!("{ROOT}/block_devices/loop0"), fs(&Arc::default()))
                .serve_at(format!("{ROOT}/block_devices/loop0"), MockLoop)
                .serve_at(
                    format!("{ROOT}/drives/usb"),
                    MockDrive {
                        removable: true,
                        can_power_off: true,
                        powered_off: Arc::clone(&served_power),
                        vendor: "SanDisk ",
                        model: "Ultra",
                        bus: "usb",
                        rotation: 0,
                    },
                )
                .serve_at(
                    format!("{ROOT}/drives/ssd"),
                    MockDrive {
                        removable: false,
                        can_power_off: false,
                        powered_off: Arc::default(),
                        vendor: "",
                        model: "",
                        bus: "",
                        rotation: -1,
                    },
                )
        };
        let (service, client) = crate::bus::pair(serve, |c| c);
        Mock {
            service,
            client: UDisks2::on(client),
            stick,
            powered_off,
        }
    }

    /// I-04: a locked volume was not listed.
    #[test]
    fn a_locked_volume_opens_with_its_passphrase_and_is_locked_after_use() {
        let mock = mock();
        let cleartext = Arc::new(Mutex::new(None));
        let path = format!("{ROOT}/block_devices/sdc1");
        let block = MockBlock {
            label: "VAULT",
            hint_name: "",
            size: 1,
            drive: "/org/freedesktop/UDisks2/drives/usb",
            ignore: false,
            id_type: "crypto_LUKS",
            crypto_backing: "/",
            device: "",
            uuid: "",
            read_only: false,
        };
        let vault = MockEncrypted {
            cleartext: Arc::clone(&cleartext),
        };
        zbus::block_on(async {
            let server = mock.service.object_server();
            server.at(path.as_str(), block).await.unwrap();
            server.at(path.as_str(), vault).await.unwrap();
        });
        let find = |label: &str| {
            let all = mock.client.list().unwrap();
            all.into_iter()
                .find(|device| device.label.as_deref() == Some(label))
        };
        let vault = find("VAULT").unwrap();
        assert!(vault.locked && vault.encrypted && vault.mount_point.is_none());
        assert_eq!(vault.filesystem, None);
        assert_eq!(
            mock.client.unlock(&vault, "open"),
            Err(DeviceError::WrongPassphrase)
        );
        // UDisks2 leaves it unlocked, and then it showed nowhere.
        mock.client
            .unlock(&vault, "of an empty volume")
            .unwrap_err();
        assert_eq!(*cleartext.lock().unwrap(), None, "locked again");
        let path = mock.client.unlock(&vault, "sesame").unwrap();
        assert_eq!(path, PathBuf::from("/run/media/u/STICK"));
        assert!(find("VAULT").is_none(), "its volume shows instead");
        let mut volume = find("STICK").unwrap();
        volume.container = Some(vault.id);
        mock.client.unmount(&volume).unwrap();
        assert_eq!(*cleartext.lock().unwrap(), None, "locked again");
        assert!(find("VAULT").is_some());
    }

    fn stick(mock: &Mock) -> Device {
        mock.client
            .list()
            .unwrap()
            .into_iter()
            .find(|device| device.label.as_deref() == Some("STICK"))
            .unwrap()
    }

    #[test]
    fn a_path_belongs_to_the_deepest_mount_above_it_with_escaped_names_decoded() {
        let table = b"\
22 1 0:21 / / rw - btrfs /dev/nvme0n1p2 rw
40 22 0:35 / /tmp rw - tmpfs tmpfs rw
41 22 8:1 / /mnt/my\\040drive rw - ext4 /dev/sda1 rw
42 22 8:2 / /mnt/data rw - ext4 /dev/sdb1 rw
";
        let mount = |path: &str| mount_point_in(table, Path::new(path));
        assert_eq!(mount("/home/u"), Some(PathBuf::from("/")));
        assert_eq!(mount("/tmp/x"), Some(PathBuf::from("/tmp")));
        assert_eq!(
            mount("/mnt/my drive/a"),
            Some(PathBuf::from("/mnt/my drive"))
        );
        assert_eq!(mount("/mnt/database"), Some(PathBuf::from("/")));
        assert_eq!(mount_point_in(b"", Path::new("/x")), None);
    }

    #[test]
    fn a_folder_without_write_permission_cannot_be_written_to() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open");
        let closed = dir.path().join("closed");
        std::fs::create_dir(&open).unwrap();
        std::fs::create_dir(&closed).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o555)).unwrap();

        assert!(can_write(&open));
        // Root may write anywhere.
        assert_eq!(can_write(&closed), rustix::process::geteuid().is_root());
        assert!(!can_write(&dir.path().join("missing")));
    }

    #[test]
    fn a_mount_point_outside_utf8_is_found_and_does_not_hide_the_others() {
        // The kernel escapes only spaces, tabs, newlines and backslashes;
        // other bytes of a mount point appear as they are.
        let table = b"\
22 1 0:21 / / rw - btrfs /dev/nvme0n1p2 rw
41 22 8:1 / /media/caf\xe9 rw - vfat /dev/sda1 rw
42 22 8:2 / /mnt/data rw - ext4 /dev/sdb1 rw
";
        let cafe = PathBuf::from(OsString::from_vec(b"/media/caf\xe9".to_vec()));

        assert_eq!(mount_point_in(table, &cafe.join("a")), Some(cafe));
        assert_eq!(
            mount_point_in(table, Path::new("/mnt/data/b")),
            Some(PathBuf::from("/mnt/data"))
        );
    }

    #[test]
    fn the_running_system_has_a_mount_for_its_root() {
        assert_eq!(mount_point_of(Path::new("/")), Some(PathBuf::from("/")));
    }

    #[test]
    fn volumes_are_listed_fixed_first_without_ignored_ones_and_disk_images() {
        let mock = mock();

        let devices = mock.client.list().unwrap();

        let labels: Vec<_> = devices
            .iter()
            .map(|device| device.label.as_deref())
            .collect();
        assert_eq!(labels, [Some("Data"), Some("STICK")]);
        let (data, stick) = (&devices[0], &devices[1]);
        assert_eq!(data.mount_point.as_deref(), Some(Path::new("/mnt/data")));
        assert!(!data.removable && !data.can_power_off());
        assert_eq!(stick.mount_point, None);
        assert_eq!(stick.size, 64_000_000_000);
        assert!(stick.removable && stick.can_power_off());
        assert_eq!(stick.id, "/org/freedesktop/UDisks2/block_devices/sdb1");
    }

    #[test]
    fn a_volume_tells_its_filesystem_and_whether_it_is_unlocked_from_an_encrypted_one() {
        let mock = mock();

        let devices = mock.client.list().unwrap();

        let (data, stick) = (&devices[0], &devices[1]);
        assert_eq!(data.filesystem.as_deref(), Some("btrfs"));
        assert!(data.encrypted);
        assert_eq!(stick.filesystem.as_deref(), Some("exfat"));
        // "/" is the service's way of saying there is no encrypted container.
        assert!(!stick.encrypted);
    }

    #[test]
    fn a_volume_tells_its_device_file_uuid_access_and_its_drive_s_model_bus_and_kind() {
        let mock = mock();
        let stick = stick(&mock).details;
        assert_eq!(stick.device_file.as_deref(), Some(Path::new("/dev/sdb1")));
        assert_eq!(stick.uuid.as_deref(), Some("1A2B-3C4D"));
        assert!(stick.read_only);
        // The maker's padding is trimmed.
        assert_eq!(stick.model.as_deref(), Some("SanDisk Ultra"));
        assert_eq!(stick.connection.as_deref(), Some("usb"));
        assert_eq!(stick.rotational, Some(false));
        let data = mock
            .client
            .list()
            .unwrap()
            .into_iter()
            .find(|device| device.label.as_deref() == Some("Data"))
            .unwrap()
            .details;
        // Nothing said is nothing shown; -1 is a disk that spins.
        assert_eq!(data.device_file, None);
        assert_eq!(data.uuid, None);
        assert_eq!(data.model, None);
        assert_eq!(data.connection, None);
        assert_eq!(data.rotational, Some(true));
        assert!(!data.read_only);
    }

    #[test]
    fn mounting_returns_the_mount_point_and_the_list_then_shows_it() {
        let mock = mock();

        let mounted = mock.client.mount(&stick(&mock)).unwrap();

        assert_eq!(mounted, Path::new("/run/media/u/STICK"));
        assert_eq!(
            stick(&mock).mount_point.as_deref(),
            Some(Path::new("/run/media/u/STICK"))
        );
    }

    #[test]
    fn unmounting_a_volume_in_use_fails_with_the_reason_and_leaves_it_mounted() {
        let mock = mock();
        mock.client.mount(&stick(&mock)).unwrap();
        mock.stick.lock().unwrap().busy = true;

        let error = mock.client.unmount(&stick(&mock)).unwrap_err();

        assert_eq!(error, DeviceError::Busy("target is busy".into()));
        assert_eq!(error.to_string(), "it is still in use (target is busy)");
        assert!(stick(&mock).mount_point.is_some());

        mock.stick.lock().unwrap().busy = false;
        mock.client.unmount(&stick(&mock)).unwrap();
        assert_eq!(stick(&mock).mount_point, None);
    }

    #[test]
    fn a_dismissed_password_prompt_is_reported_as_missing_permission() {
        let mock = mock();
        mock.stick.lock().unwrap().locked = true;

        let error = mock.client.mount(&stick(&mock)).unwrap_err();

        assert_eq!(error, DeviceError::NotAuthorized("dismissed".into()));
    }

    #[test]
    fn a_removable_drive_can_be_powered_off_and_a_fixed_one_cannot() {
        let mock = mock();
        let devices = mock.client.list().unwrap();

        mock.client.power_off(&devices[1]).unwrap();
        assert!(*mock.powered_off.lock().unwrap());
        assert!(matches!(
            mock.client.power_off(&devices[0]),
            Err(DeviceError::Other(_))
        ));
    }

    #[test]
    fn plugging_in_a_drive_is_noticed() {
        let mock = mock();
        let (noticed, notices) = mpsc::channel();
        mock.client
            .watch(Box::new(move || {
                let _ = noticed.send(());
            }))
            .unwrap();

        // A new volume appears on the service.
        zbus::block_on(mock.service.object_server().at(
            format!("{ROOT}/block_devices/sdc1"),
            MockBlock {
                label: "NEW",
                hint_name: "",
                size: 1,
                drive: "/",
                ignore: false,
                id_type: "",
                crypto_backing: "/",
                device: "/dev/sdc1",
                uuid: "",
                read_only: false,
            },
        ))
        .unwrap();
        zbus::block_on(
            mock.service
                .object_server()
                .at(format!("{ROOT}/block_devices/sdc1"), fs(&Arc::default())),
        )
        .unwrap();

        notices.recv_timeout(Duration::from_secs(20)).unwrap();
        let labels: Vec<_> = mock
            .client
            .list()
            .unwrap()
            .into_iter()
            .filter_map(|device| device.label)
            .collect();
        assert!(labels.contains(&"NEW".to_owned()), "{labels:?}");
    }

    #[test]
    fn usage_reports_size_and_free_space_of_a_mounted_filesystem() {
        let (total, free) = usage(Path::new("/")).unwrap();
        assert!(total > 0 && free <= total);
        assert_eq!(usage(Path::new("/nonexistent/mount/point")), None);
    }
}
