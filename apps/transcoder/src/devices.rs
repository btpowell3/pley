// SPDX-License-Identifier: AGPL-3.0-only
//! The GPUs this computer (or container) shows FFmpeg: the render node VAAPI
//! uses, and what [`crate::ffmpeg`]'s cached detection depends on besides
//! FFmpeg, so that a GPU given later (a Docker add-on, a driver installed) is
//! tried.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::OnceLock;

/// The render node when nothing better is known.
const DEFAULT_RENDER_NODE: &str = "/dev/dri/renderD128";

/// The kernel drivers of GPUs VAAPI encodes on: Intel's and AMD's.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const VAAPI_DRIVERS: [&str; 4] = ["i915", "xe", "amdgpu", "radeon"];

/// The render node VAAPI uses: `PLEY_VAAPI_DEVICE`, else the first Intel or
/// AMD one (a computer with an NVIDIA card or two GPUs has several), else the
/// first one.
pub fn vaapi_device() -> &'static str {
    static DEVICE: OnceLock<String> = OnceLock::new();
    DEVICE.get_or_init(|| match std::env::var("PLEY_VAAPI_DEVICE") {
        Ok(device) if !device.trim().is_empty() => device.trim().to_owned(),
        _ => pick_render_node(&render_nodes()),
    })
}

/// The kernel drivers of Intel's GPUs, the only ones Quick Sync runs on.
const INTEL_DRIVERS: [&str; 2] = ["i915", "xe"];

/// The render node Quick Sync uses on Linux: `PLEY_VAAPI_DEVICE` where it
/// isn't another maker's GPU, else the first Intel one, else VAAPI's.
/// FFmpeg's own pick is the first render node, which is an NVIDIA or AMD
/// GPU's on a computer that has one beside Intel's.
pub fn qsv_device() -> &'static str {
    static DEVICE: OnceLock<String> = OnceLock::new();
    DEVICE.get_or_init(|| {
        let wanted = std::env::var("PLEY_VAAPI_DEVICE").ok().filter(|d| !d.trim().is_empty());
        pick_qsv_node(&render_nodes(), wanted.as_deref().map(str::trim)).unwrap_or_else(|| vaapi_device().to_owned())
    })
}

/// `wanted` unless it is a render node whose driver isn't Intel's (VAAPI
/// pointed at an AMD card on a computer with Intel graphics too), else the
/// first Intel node.
fn pick_qsv_node(nodes: &[(String, Option<String>)], wanted: Option<&str>) -> Option<String> {
    let driver_of = |path: &str| {
        nodes
            .iter()
            .find(|(node, _)| path.strip_prefix("/dev/dri/") == Some(node.as_str()))
            .and_then(|(_, d)| d.as_deref())
    };
    wanted
        .filter(|path| driver_of(path).is_none_or(|d| INTEL_DRIVERS.contains(&d)))
        .map(str::to_owned)
        .or_else(|| pick_intel_node(nodes))
}

fn pick_intel_node(nodes: &[(String, Option<String>)]) -> Option<String> {
    nodes
        .iter()
        .find(|(_, driver)| driver.as_deref().is_some_and(|d| INTEL_DRIVERS.contains(&d)))
        .map(|(node, _)| format!("/dev/dri/{node}"))
}

/// Where Rockchip's MPP reads which chip it runs on, and so which codecs it
/// has. In a container it points into `/sys/firmware`, which Docker hides.
pub const DEVICE_TREE_CHIP: &str = "/proc/device-tree/compatible";

/// Why Rockchip's MPP can't read [`DEVICE_TREE_CHIP`]: each cause has its
/// own Docker option, which the log names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipHidden {
    /// The file is missing or empty, as where Docker hides `/sys/firmware`
    /// (without `systempaths=unconfined`). That also hides whether AppArmor
    /// would refuse it.
    Masked,
    /// The file is there and reading it is refused, as AppArmor's profile
    /// for Docker does (`deny /sys/firmware/** rwklx`).
    Denied,
}

/// Rockchip's video engines are here, but MPP can't read which chip they
/// are on ([`DEVICE_TREE_CHIP`]), and why: it then takes the chip for one
/// with H.264 and none of HEVC, VP9 or AV1.
pub fn rockchip_chip_hidden() -> Option<ChipHidden> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    chip_hidden(Path::new("/dev/mpp_service"), Path::new(DEVICE_TREE_CHIP))
}

/// Rockchip's devices that are here but that Pley may not open, checked
/// without opening them: MPP's, without which nothing is decoded or encoded
/// on the chip, and RGA's, without which nothing is decoded on it (jobs send
/// every frame from its decoder through RGA) while MPP still encodes.
pub fn rockchip_devices_closed() -> Vec<&'static str> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    ["/dev/mpp_service", "/dev/rga"].into_iter().filter(|device| device_state(device) == "1").collect()
}

/// [`rockchip_chip_hidden`] with MPP's device at `mpp` and the chip's name
/// in `tree`. An empty file tells MPP no more than a missing one.
fn chip_hidden(mpp: &Path, tree: &Path) -> Option<ChipHidden> {
    if !mpp.exists() {
        return None;
    }
    match std::fs::read(tree) {
        Ok(name) if !name.is_empty() => None,
        Ok(_) => Some(ChipHidden::Masked),
        Err(e) => Some(hidden_by(e.kind())),
    }
}

/// What kept the chip's name from being read, by the error: a refusal is
/// AppArmor's, and anything else is taken for Docker's mask, whose fix
/// names both options.
fn hidden_by(error: ErrorKind) -> ChipHidden {
    match error {
        ErrorKind::PermissionDenied => ChipHidden::Denied,
        _ => ChipHidden::Masked,
    }
}

/// The device of a Mali GPU's vendor driver (Rockchip's RK3588 and the
/// like), which tone maps HDR through OpenCL with Arm's driver, libmali.
pub const MALI_DEVICE: &str = "/dev/mali0";

/// Where OpenCL's loader (ocl-icd) lists its drivers, a `.icd` file each.
const OPENCL_VENDORS: &str = "/etc/OpenCL/vendors";

/// What to say where a Mali GPU is here ([`MALI_DEVICE`]) and FFmpeg has
/// OpenCL's tone mapper, but it doesn't work: the Mali driver is missing,
/// or doesn't load. An FFmpeg without it says nothing of the driver.
pub fn mali_hint(mali_present: bool, ffmpeg_has_opencl: bool, opencl_works: bool) -> Option<&'static str> {
    (mali_present && ffmpeg_has_opencl && !opencl_works).then_some(
        "a Mali GPU (/dev/mali0) is here, but OpenCL doesn't work with it, so it doesn't tone map HDR: OpenCL \
         needs the Mali driver (libmali); in Docker, compose.mali.yaml hands over the host's \
         (deploy/docker/README.md)",
    )
}

/// The Mali GPU's device as this process finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MaliAccess {
    /// Its permission bits.
    mode: u32,
    /// Its group.
    gid: u32,
    /// This process may open it for reading and writing, as OpenCL does:
    /// its group fixed, or the device's mode changed, it is tested again.
    open: bool,
}

/// The part of [`stamp`] OpenCL's drivers make: the Mali GPU's device
/// ([`MaliAccess`], `None` where there is none), the driver
/// `OCL_ICD_VENDORS` names in place of the loader's list with its size and
/// modification time where it is there (as a Docker add-on hands over the
/// host's Mali driver), and the drivers the loader lists, in order. A driver
/// installed, handed over or swapped later is then tested; nothing changed,
/// the stamp stays the same.
fn opencl_stamp(
    mali: Option<MaliAccess>,
    vendors: Option<(&str, Option<(u64, u64)>)>,
    mut icds: Vec<String>,
) -> String {
    icds.sort();
    let mali = match mali {
        None => "0".to_owned(),
        Some(m) => format!("{:o}:{}:{}", m.mode, m.gid, if m.open { "rw" } else { "no" }),
    };
    let vendors = match vendors {
        None => String::new(),
        Some((path, Some((len, mtime)))) => format!("{path}:{len}:{mtime}"),
        Some((path, None)) => format!("{path}:missing"),
    };
    format!("|mali={mali}|ocl={vendors}|icd={}", icds.join(","))
}

/// [`opencl_stamp`] for this computer.
fn opencl_state() -> String {
    let vendors = std::env::var("OCL_ICD_VENDORS").ok().filter(|v| !v.is_empty());
    let icds = std::fs::read_dir(OPENCL_VENDORS)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".icd"))
                .collect()
        })
        .unwrap_or_default();
    opencl_stamp(mali_access(), vendors.as_deref().map(|v| (v, size_and_mtime(v))), icds)
}

/// A file's size and modification time (whole seconds), as the cache's key
/// has FFmpeg's.
fn size_and_mtime(path: &str) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    Some((meta.len(), mtime.map_or(0, |d| d.as_secs())))
}

/// [`MaliAccess`] for [`MALI_DEVICE`], from its metadata and `access(2)`,
/// which checks the process's user and groups without opening the device.
#[cfg(target_os = "linux")]
fn mali_access() -> Option<MaliAccess> {
    use std::os::unix::fs::MetadataExt;

    let meta = std::fs::metadata(MALI_DEVICE).ok()?;
    let path = std::ffi::CString::new(MALI_DEVICE).ok()?;
    // SAFETY: a NUL-terminated path; nothing is opened. Pley's real and
    // effective ids are the same, so access(2)'s real ones are what an open
    // would check.
    let open = unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) } == 0;
    Some(MaliAccess { mode: meta.mode() & 0o7777, gid: meta.gid(), open })
}

#[cfg(not(target_os = "linux"))]
fn mali_access() -> Option<MaliAccess> {
    None
}

/// What detection's results depend on besides FFmpeg: the render nodes and
/// their drivers, NVIDIA's driver, WSL's GPU, Rockchip's video engines
/// (MPP's and RGA's devices, which a Docker add-on hands over, and whether
/// MPP can read the chip's name), and OpenCL's drivers ([`opencl_stamp`]).
pub fn stamp() -> String {
    let nodes: Vec<String> =
        render_nodes().iter().map(|(node, driver)| format!("{node}={}", driver.as_deref().unwrap_or("?"))).collect();
    let nvidia = std::fs::read_to_string("/proc/driver/nvidia/version")
        .ok()
        .and_then(|text| text.lines().next().map(str::to_owned))
        .unwrap_or_default();
    let present = |path: &str| if Path::new(path).exists() { "1" } else { "0" };
    // Rockchip's devices, each of which can have a group of its own
    // (deploy/docker/README.md): one given to Pley later is tested again.
    format!(
        "{}|vaapi={}|nvidia={}:{nvidia}|dxg={}|rkmpp={},{}{}{}",
        nodes.join(","),
        vaapi_device(),
        present("/dev/nvidia0"),
        present("/dev/dxg"),
        device_state("/dev/mpp_service"),
        device_state("/dev/rga"),
        if rockchip_chip_hidden().is_some() { ":chip-hidden" } else { "" },
        opencl_state()
    )
}

/// A device for the cache's key: "0" missing, "1" there, "rw" there and Pley
/// may read and write it, checked without opening it, as [`mali_access`]
/// does.
fn device_state(path: &str) -> &'static str {
    if !Path::new(path).exists() {
        "0"
    } else if may_open(path) {
        "rw"
    } else {
        "1"
    }
}

#[cfg(target_os = "linux")]
fn may_open(path: &str) -> bool {
    let Ok(path) = std::ffi::CString::new(path) else { return false };
    // SAFETY: a NUL-terminated path; nothing is opened (see `mali_access`).
    unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

#[cfg(not(target_os = "linux"))]
fn may_open(_: &str) -> bool {
    false
}

fn pick_render_node(nodes: &[(String, Option<String>)]) -> String {
    nodes
        .iter()
        .find(|(_, driver)| driver.as_deref().is_some_and(|d| VAAPI_DRIVERS.contains(&d)))
        .or(nodes.first())
        .map(|(node, _)| format!("/dev/dri/{node}"))
        .unwrap_or_else(|| DEFAULT_RENDER_NODE.to_owned())
}

/// `/dev/dri`'s render nodes in order (`renderD128`, …), each with its
/// kernel driver. The driver is found by the node's device number, which
/// is the host's in a container too, where the node's name may not be.
#[cfg(target_os = "linux")]
fn render_nodes() -> Vec<(String, Option<String>)> {
    use std::os::unix::fs::MetadataExt;

    let Ok(entries) = std::fs::read_dir("/dev/dri") else {
        return Vec::new();
    };
    let mut nodes: Vec<(u32, String, Option<String>)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let number = name.strip_prefix("renderD")?.parse().ok()?;
            let rdev = std::fs::metadata(entry.path()).ok()?.rdev();
            let driver = std::fs::read_link(format!("/sys/dev/char/{}:{}/device/driver", major(rdev), minor(rdev)))
                .ok()
                .and_then(|link| link.file_name().map(|n| n.to_string_lossy().into_owned()));
            Some((number, name, driver))
        })
        .collect();
    nodes.sort();
    nodes.into_iter().map(|(_, name, driver)| (name, driver)).collect()
}

#[cfg(not(target_os = "linux"))]
fn render_nodes() -> Vec<(String, Option<String>)> {
    Vec::new()
}

/// Linux's device number halves (glibc's `gnu_dev_major` and `gnu_dev_minor`).
#[cfg(target_os = "linux")]
fn major(dev: u64) -> u64 {
    ((dev & 0x0000_0000_000f_ff00) >> 8) | ((dev & 0xffff_f000_0000_0000) >> 32)
}

#[cfg(target_os = "linux")]
fn minor(dev: u64) -> u64 {
    (dev & 0x0000_0000_0000_00ff) | ((dev & 0x0000_0fff_fff0_0000) >> 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(list: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        list.iter().map(|(n, d)| ((*n).to_owned(), d.map(str::to_owned))).collect()
    }

    #[test]
    fn vaapi_takes_the_intel_or_amd_gpu() {
        // An NVIDIA card first, the processor's Intel graphics second.
        assert_eq!(
            pick_render_node(&nodes(&[("renderD128", Some("nvidia")), ("renderD129", Some("i915"))])),
            "/dev/dri/renderD129"
        );
        assert_eq!(
            pick_render_node(&nodes(&[("renderD128", Some("amdgpu")), ("renderD129", Some("xe"))])),
            "/dev/dri/renderD128"
        );
        // A container's one node, whatever its driver reads as.
        assert_eq!(pick_render_node(&nodes(&[("renderD128", None)])), "/dev/dri/renderD128");
        assert_eq!(pick_render_node(&[]), DEFAULT_RENDER_NODE);
    }

    #[test]
    fn quick_sync_takes_the_intel_gpu() {
        // AMD's first: VAAPI takes it, Quick Sync Intel's.
        let both = nodes(&[("renderD128", Some("amdgpu")), ("renderD129", Some("i915"))]);
        assert_eq!(pick_render_node(&both), "/dev/dri/renderD128");
        assert_eq!(pick_intel_node(&both).as_deref(), Some("/dev/dri/renderD129"));
        assert_eq!(pick_intel_node(&nodes(&[("renderD128", Some("xe"))])).as_deref(), Some("/dev/dri/renderD128"));
        // None known: VAAPI's node.
        assert_eq!(pick_intel_node(&nodes(&[("renderD128", None)])), None);

        // PLEY_VAAPI_DEVICE: taken where it is Intel's or its driver isn't
        // known (a container, a path of another form)…
        let pick = |wanted| pick_qsv_node(&both, Some(wanted));
        assert_eq!(pick("/dev/dri/renderD129").as_deref(), Some("/dev/dri/renderD129"));
        assert_eq!(
            pick("/dev/dri/by-path/pci-0000:00:02.0-render").as_deref(),
            Some("/dev/dri/by-path/pci-0000:00:02.0-render")
        );
        // …not where it is the AMD card VAAPI was pointed at.
        assert_eq!(pick("/dev/dri/renderD128").as_deref(), Some("/dev/dri/renderD129"));
        assert_eq!(pick_qsv_node(&both, None).as_deref(), Some("/dev/dri/renderD129"));
    }

    #[test]
    fn a_device_is_known_by_whether_pley_may_open_it() {
        let dir = tempfile::tempdir().unwrap();
        let rga = dir.path().join("rga");
        assert_eq!(device_state(&rga.to_string_lossy()), "0");
        std::fs::write(&rga, b"").unwrap();
        // Only Linux checks access (access(2)); elsewhere, there is all it says.
        assert_eq!(device_state(&rga.to_string_lossy()), if cfg!(target_os = "linux") { "rw" } else { "1" });
    }

    #[test]
    fn a_chip_is_hidden_where_mpp_cant_read_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let (mpp, tree) = (dir.path().join("mpp_service"), dir.path().join("compatible"));
        // No MPP, so no Rockchip engines to name: whatever the device tree.
        assert_eq!(chip_hidden(&mpp, &tree), None);
        std::fs::write(&tree, b"").unwrap();
        assert_eq!(chip_hidden(&mpp, &tree), None);
        std::fs::write(&tree, b"radxa,rock-5b\0rockchip,rk3588\0").unwrap();
        assert_eq!(chip_hidden(&mpp, &tree), None);

        // MPP's device, and the name it reads.
        std::fs::write(&mpp, b"").unwrap();
        assert_eq!(chip_hidden(&mpp, &tree), None);
        // Nothing in it: MPP learns no chip from that.
        std::fs::write(&tree, b"").unwrap();
        assert_eq!(chip_hidden(&mpp, &tree), Some(ChipHidden::Masked));
        // Docker's mask leaves /sys/firmware empty: the file isn't there.
        std::fs::remove_file(&tree).unwrap();
        assert_eq!(chip_hidden(&mpp, &tree), Some(ChipHidden::Masked));
    }

    #[test]
    fn a_refused_read_is_told_from_a_masked_file() {
        // AppArmor refuses the read of a file that is there.
        assert_eq!(hidden_by(ErrorKind::PermissionDenied), ChipHidden::Denied);
        // Anything else is taken for the mask.
        for other in [ErrorKind::NotFound, ErrorKind::InvalidInput, ErrorKind::Other] {
            assert_eq!(hidden_by(other), ChipHidden::Masked, "{other:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_chip_whose_name_may_not_be_read_is_denied() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let (mpp, tree) = (dir.path().join("mpp_service"), dir.path().join("compatible"));
        std::fs::write(&mpp, b"").unwrap();
        std::fs::write(&tree, b"radxa,rock-5b\0rockchip,rk3588\0").unwrap();
        std::fs::set_permissions(&tree, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads a file whatever its mode, so nothing is refused where
        // the tests run as root, as in Docker.
        if std::fs::read(&tree).is_ok() {
            return;
        }
        assert_eq!(chip_hidden(&mpp, &tree), Some(ChipHidden::Denied));
    }

    #[test]
    fn opencl_drivers_given_later_are_tested() {
        let icds = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        // The image as it is: NVIDIA's driver listed, no Mali GPU.
        let image = opencl_stamp(None, None, icds(&["nvidia.icd"]));
        assert_eq!(image, "|mali=0|ocl=|icd=nvidia.icd");
        // The Mali add-on: its device, and the host's driver in place of the list.
        let lib = "/usr/lib/pley/mali/libmali.so.1";
        let device = MaliAccess { mode: 0o660, gid: 44, open: true };
        let driver = Some((1_234_567, 1_700_000_000));
        let stamp = |device, driver| opencl_stamp(Some(device), Some((lib, driver)), icds(&["nvidia.icd"]));
        let added = stamp(device, driver);
        assert_eq!(added, "|mali=660:44:rw|ocl=/usr/lib/pley/mali/libmali.so.1:1234567:1700000000|icd=nvidia.icd");
        // The same at every start while nothing changes.
        assert_eq!(stamp(device, driver), added);
        // The driver named but not there (its bind mount missing), or another
        // put in its place (a GBM build for an X11 one).
        assert_ne!(stamp(device, None), added);
        assert_ne!(stamp(device, Some((2_345_678, 1_700_000_000))), added);
        assert_ne!(stamp(device, Some((1_234_567, 1_700_000_001))), added);
        // The device out of reach, then its group fixed (PLEY_MALI_GID), or
        // its mode changed.
        assert_ne!(stamp(MaliAccess { open: false, ..device }, driver), added);
        assert_ne!(stamp(MaliAccess { gid: 45, ..device }, driver), added);
        assert_ne!(stamp(MaliAccess { mode: 0o666, ..device }, driver), added);
        // A driver installed on the host, in whatever order the folder lists them.
        assert_eq!(
            opencl_stamp(None, None, icds(&["nvidia.icd", "mali.icd"])),
            opencl_stamp(None, None, icds(&["mali.icd", "nvidia.icd"]))
        );
        assert_ne!(opencl_stamp(None, None, icds(&["mali.icd", "nvidia.icd"])), image);
    }

    #[test]
    fn a_mali_gpu_without_opencl_is_pointed_out() {
        let hint = mali_hint(true, true, false).expect("a Mali GPU OpenCL doesn't work with");
        assert!(hint.contains("compose.mali.yaml") && hint.contains("libmali"), "{hint}");
        // OpenCL tone maps on it, or there's no Mali GPU: nothing to say.
        assert_eq!(mali_hint(true, true, true), None);
        assert_eq!(mali_hint(false, true, false), None);
        assert_eq!(mali_hint(false, true, true), None);
        // An FFmpeg without OpenCL's tone mapper: the driver isn't to blame.
        assert_eq!(mali_hint(true, false, false), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn device_numbers_split_as_glibc_does() {
        // glibc's gnu_dev_makedev.
        let makedev = |major: u64, minor: u64| {
            ((major & 0xfff) << 8) | ((major & !0xfff) << 32) | (minor & 0xff) | ((minor & !0xff) << 12)
        };
        for (ma, mi) in [(226, 128), (226, 129), (0x1234, 0x56789)] {
            let dev = makedev(ma, mi);
            assert_eq!((major(dev), minor(dev)), (ma, mi));
        }
    }
}
