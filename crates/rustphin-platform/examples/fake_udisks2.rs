//! A stand-in for the UDisks2 device service, for interface tests only
//! (W-148, docs/testing.md "Drive cards").
//!
//! It claims `org.freedesktop.UDisks2` on the bus `DBUS_SYSTEM_BUS_ADDRESS`
//! names, which must be a private bus started for the test: it refuses to
//! start without that variable, so it never stands beside the machine's
//! real service. Rustphin started with the same variable lists its six
//! volumes and sends it every Mount, Unmount and PowerOff, which it prints.
//! Nothing is mounted or powered off for real: a "mount point" is a folder
//! under the folder given, created at start.
//!
//! One is an encrypted container without a name (512 GB). The passphrase
//! "sesame" unlocks its volume "VAULT"; "empty" unlocks one that holds
//! nothing to mount.
//!
//! With `--plug-after SECONDS` it adds a seventh volume, "LATE" (vfat,
//! removable, not mounted), that many seconds after it starts, as plugging
//! in a stick does (W-252).
//!
//! ```sh
//! dbus-daemon --session --nofork --print-address --address=unix:path=/tmp/home/system-bus &
//! DBUS_SYSTEM_BUS_ADDRESS=unix:path=/tmp/home/system-bus \
//!     cargo run -p rustphin-platform --example fake_udisks2 -- /tmp/home/drives
//! ```

use std::{
    collections::HashMap,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use zbus::{
    ObjectPath, OwnedObjectPath, OwnedVariant as OwnedValue, connection::Builder,
    fdo::ObjectManager, interface, object_server::SignalEmitter,
};

const ROOT: &str = "/org/freedesktop/UDisks2";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.UDisks2.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    DeviceBusy(String),
    Failed(String),
}

/// Prints one request, at once, for the test to read.
fn log(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn object_path(path: &str) -> zbus::fdo::Result<OwnedObjectPath> {
    ObjectPath::try_from(path)
        .map(OwnedObjectPath::from)
        .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
}

struct Block {
    label: &'static str,
    size: u64,
    drive: &'static str,
    id_type: &'static str,
    crypto_backing: &'static str,
    /// The device file, for Properties (W-153).
    device: &'static str,
    uuid: &'static str,
    read_only: bool,
}

#[interface(name = "org.freedesktop.UDisks2.Block")]
impl Block {
    #[zbus(property)]
    fn id_label(&self) -> String {
        self.label.to_owned()
    }
    #[zbus(property)]
    fn hint_name(&self) -> String {
        String::new()
    }
    #[zbus(property)]
    fn size(&self) -> u64 {
        self.size
    }
    #[zbus(property)]
    fn drive(&self) -> zbus::fdo::Result<OwnedObjectPath> {
        object_path(self.drive)
    }
    #[zbus(property)]
    fn hint_ignore(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn id_type(&self) -> String {
        self.id_type.to_owned()
    }
    #[zbus(property)]
    fn crypto_backing_device(&self) -> zbus::fdo::Result<OwnedObjectPath> {
        object_path(self.crypto_backing)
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

/// A volume's state, shared by its filesystem object.
struct Volume {
    name: &'static str,
    /// Where Mount puts it.
    mount_at: PathBuf,
    mounted: bool,
    /// The system's own volume: never unmounted.
    fixed_mount: bool,
}

struct Filesystem(Arc<Mutex<Volume>>);

impl Filesystem {
    fn volume(&self) -> std::sync::MutexGuard<'_, Volume> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[interface(name = "org.freedesktop.UDisks2.Filesystem")]
impl Filesystem {
    #[zbus(property)]
    fn mount_points(&self) -> Vec<Vec<u8>> {
        let volume = self.volume();
        if volume.mounted {
            vec![[volume.mount_at.as_os_str().as_encoded_bytes(), b"\0"].concat()]
        } else {
            Vec::new()
        }
    }

    async fn mount(
        &self,
        _options: HashMap<String, OwnedValue>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, Refusal> {
        let path = {
            let mut volume = self.volume();
            log(&format!("Mount {}", volume.name));
            if volume.mounted {
                return Err(Refusal::Failed("already mounted".into()));
            }
            volume.mounted = true;
            volume.mount_at.to_string_lossy().into_owned()
        };
        self.mount_points_changed(&emitter).await?;
        Ok(path)
    }

    async fn unmount(
        &self,
        _options: HashMap<String, OwnedValue>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Refusal> {
        {
            let mut volume = self.volume();
            log(&format!("Unmount {}", volume.name));
            if volume.fixed_mount {
                return Err(Refusal::DeviceBusy("the system runs from it".into()));
            }
            volume.mounted = false;
        }
        self.mount_points_changed(&emitter).await?;
        Ok(())
    }
}

/// The encrypted container, and the volume in it while it is unlocked.
struct Encrypted {
    /// Where its volume is mounted.
    mount_at: PathBuf,
    open: bool,
}

const VAULT: &str = "/org/freedesktop/UDisks2/block_devices/sdd1";
const VAULT_OPEN: &str = "/org/freedesktop/UDisks2/block_devices/dm_2d7";

#[interface(name = "org.freedesktop.UDisks2.Encrypted")]
impl Encrypted {
    #[zbus(property)]
    fn cleartext_device(&self) -> zbus::fdo::Result<OwnedObjectPath> {
        object_path(if self.open { VAULT_OPEN } else { "/" })
    }

    async fn unlock(
        &mut self,
        passphrase: &str,
        _options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<OwnedObjectPath, Refusal> {
        log("Unlock VAULT");
        if self.open {
            return Err(Refusal::Failed(
                "Device /dev/sdd1 is already unlocked as /dev/dm-7".into(),
            ));
        }
        if !["sesame", "empty"].contains(&passphrase) {
            return Err(Refusal::Failed(
                "Error unlocking /dev/sdd1: Failed to activate device: Incorrect passphrase".into(),
            ));
        }
        let (label, id_type) = match passphrase {
            "sesame" => ("VAULT", "ext4"),
            _ => ("", ""),
        };
        let block = Block {
            label,
            size: 512_000_000_000,
            drive: "/",
            id_type,
            crypto_backing: VAULT,
            device: "/dev/dm-7",
            uuid: "",
            read_only: false,
        };
        server.at(VAULT_OPEN, block).await?;
        if passphrase == "sesame" {
            let volume = Volume {
                name: "VAULT",
                mount_at: self.mount_at.clone(),
                mounted: false,
                fixed_mount: false,
            };
            server
                .at(VAULT_OPEN, Filesystem(Arc::new(Mutex::new(volume))))
                .await?;
        }
        self.open = true;
        self.cleartext_device_changed(&emitter).await?;
        object_path(VAULT_OPEN).map_err(|error| Refusal::Failed(error.to_string()))
    }

    async fn lock(
        &mut self,
        _options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Refusal> {
        log("Lock VAULT");
        let _ = server.remove::<Filesystem, _>(VAULT_OPEN).await;
        let _ = server.remove::<Block, _>(VAULT_OPEN).await;
        self.open = false;
        self.cleartext_device_changed(&emitter).await?;
        Ok(())
    }
}

struct Drive {
    name: &'static str,
    removable: bool,
    can_power_off: bool,
    vendor: &'static str,
    model: &'static str,
    bus: &'static str,
    rotation: i32,
}

#[interface(name = "org.freedesktop.UDisks2.Drive")]
impl Drive {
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
    fn power_off(&self, _options: HashMap<String, OwnedValue>) -> Result<(), Refusal> {
        log(&format!("PowerOff {}", self.name));
        if self.can_power_off {
            Ok(())
        } else {
            Err(Refusal::Failed("this drive cannot be powered off".into()))
        }
    }
}

/// One volume of the stand-in.
struct Spec {
    object: &'static str,
    block: Block,
    mounted: bool,
    /// Its mount point: "/" for the system's, else a folder under the root given.
    system: bool,
}

const NVME: &str = "/org/freedesktop/UDisks2/drives/nvme";
const STICK: &str = "/org/freedesktop/UDisks2/drives/usb_stick";
const DISK: &str = "/org/freedesktop/UDisks2/drives/usb_disk";

fn specs() -> Vec<Spec> {
    let block = |label, size, drive, id_type, device, uuid| Block {
        label,
        size,
        drive,
        id_type,
        crypto_backing: "/",
        device,
        uuid,
        read_only: false,
    };
    vec![
        Spec {
            object: "nvme0n1p2",
            block: block(
                "",
                1_000_000_000_000,
                NVME,
                "btrfs",
                "/dev/nvme0n1p2",
                "0f6a3c1e-5b7d-4e2a-9c8b-1d2e3f4a5b6c",
            ),
            mounted: true,
            system: true,
        },
        Spec {
            object: "dm_2d0",
            block: Block {
                crypto_backing: "/org/freedesktop/UDisks2/block_devices/nvme0n1p3",
                ..block(
                    "Data",
                    512_000_000_000,
                    NVME,
                    "btrfs",
                    "/dev/dm-0",
                    "7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e5f",
                )
            },
            mounted: true,
            system: false,
        },
        Spec {
            object: "sdb1",
            block: block(
                "STICK",
                64_000_000_000,
                STICK,
                "exfat",
                "/dev/sdb1",
                "1A2B-3C4D",
            ),
            mounted: true,
            system: false,
        },
        Spec {
            object: "sdc1",
            block: block(
                "BACKUP",
                2_000_000_000_000,
                DISK,
                "ext4",
                "/dev/sdc1",
                "a1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
            ),
            mounted: false,
            system: false,
        },
        Spec {
            object: "nvme0n1p4",
            block: Block {
                read_only: true,
                ..block(
                    "FULL",
                    8_000_000_000,
                    NVME,
                    "squashfs",
                    "/dev/nvme0n1p4",
                    "",
                )
            },
            mounted: true,
            system: false,
        },
    ]
}

/// Adds the "LATE" volume after `seconds`, on a thread of its own: the
/// object server announces it with InterfacesAdded, as UDisks2 does.
fn plug_later(
    connection: zbus::Connection,
    root: &Path,
    seconds: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    let volume = Arc::new(Mutex::new(Volume {
        name: "LATE",
        mount_at: root.join("LATE"),
        mounted: false,
        fixed_mount: false,
    }));
    let block = Block {
        label: "LATE",
        size: 16_000_000_000,
        drive: STICK,
        id_type: "vfat",
        crypto_backing: "/",
        device: "/dev/sde1",
        uuid: "5E6F-7A8B",
        read_only: false,
    };
    std::thread::Builder::new()
        .name("plug".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            let path = format!("{ROOT}/block_devices/sde1");
            let server = connection.object_server();
            let added = zbus::block_on(async {
                server.at(path.as_str(), block).await?;
                server.at(path.as_str(), Filesystem(volume)).await
            });
            match added {
                Ok(_) => log("plugged in LATE"),
                Err(error) => log(&format!("LATE could not be added: {error}")),
            }
        })?;
    Ok(())
}

async fn serve(root: &Path) -> Result<zbus::Connection, Box<dyn std::error::Error>> {
    let mut builder = Builder::system()
        .name("org.freedesktop.UDisks2")
        .serve_at(ROOT, ObjectManager);
    for spec in specs() {
        let name = if spec.block.label.is_empty() {
            "System"
        } else {
            spec.block.label
        };
        let mount_at = if spec.system {
            PathBuf::from("/")
        } else {
            let folder = root.join(name);
            std::fs::create_dir_all(&folder)?;
            folder
        };
        let volume = Arc::new(Mutex::new(Volume {
            name,
            mount_at,
            mounted: spec.mounted,
            fixed_mount: spec.system,
        }));
        let path = format!("{ROOT}/block_devices/{}", spec.object);
        builder = builder
            .serve_at(path.clone(), spec.block)
            .serve_at(path, Filesystem(volume));
    }
    let vault = Block {
        label: "",
        size: 512_000_000_000,
        drive: DISK,
        id_type: "crypto_LUKS",
        crypto_backing: "/",
        device: "/dev/sdd1",
        uuid: "",
        read_only: false,
    };
    let mount_at = root.join("VAULT");
    std::fs::create_dir_all(&mount_at)?;
    let open = false;
    builder = builder
        .serve_at(VAULT, vault)
        .serve_at(VAULT, Encrypted { mount_at, open });
    for (path, name, removable, can_power_off, vendor, model, bus, rotation) in [
        (NVME, "nvme", false, false, "", "Example NVMe SSD", "", 0),
        (
            STICK,
            "usb_stick",
            true,
            true,
            "Example",
            "Flash Drive",
            "usb",
            0,
        ),
        (
            DISK,
            "usb_disk",
            true,
            true,
            "Example",
            "Portable Disk",
            "usb",
            5400,
        ),
    ] {
        builder = builder.serve_at(
            path,
            Drive {
                name,
                removable,
                can_power_off,
                vendor,
                model,
                bus,
                rotation,
            },
        );
    }
    Ok(builder.build().await?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS").is_none() {
        return Err("set DBUS_SYSTEM_BUS_ADDRESS to a private test bus; \
                    the stand-in never serves the machine's system bus"
            .into());
    }
    let usage = "usage: fake_udisks2 <folder for the mount points> [--plug-after SECONDS]";
    let mut args = std::env::args_os().skip(1);
    let root = args.next().map(PathBuf::from).ok_or(usage)?;
    let plug_after = match (args.next(), args.next()) {
        (None, _) => None,
        (Some(flag), Some(seconds)) if flag == "--plug-after" => Some(
            seconds
                .to_str()
                .and_then(|seconds| seconds.parse::<u64>().ok())
                .ok_or(usage)?,
        ),
        _ => return Err(usage.into()),
    };
    std::fs::create_dir_all(&root)?;
    let root = root.canonicalize()?;
    // zbus 6 serves only while a thread is inside `block_on`: this one, for ever.
    zbus::block_on(async {
        let connection = serve(&root).await?;
        log(&format!("fake UDisks2 serving under {}", root.display()));
        if let Some(seconds) = plug_after {
            plug_later(connection.clone(), &root, seconds)?;
        }
        std::future::pending::<Result<(), Box<dyn std::error::Error>>>().await
    })
}
