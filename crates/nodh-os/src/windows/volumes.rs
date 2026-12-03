//! Volume facts on Windows: the volume GUID, the bus, and whether the disk spins.

use super::ffi::{SHARE_ALL, from_wide, volume_root};
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeMmc, BusTypeSd, BusTypeUsb, GetVolumeNameForVolumeMountPointW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
    StorageDeviceSeekPenaltyProperty,
};

/// `\\?\Volume{GUID}\` for the volume holding `path`.
fn volume_name(path: &Path) -> Option<PathBuf> {
    let root = volume_root(path).ok()?;
    let mut buf = [0u16; 64];
    let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: `root` is NUL-terminated and ends in a backslash, as the call requires;
    // `buf` is a live buffer of `len` units.
    let ok = unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), buf.as_mut_ptr(), len) };
    (ok != 0).then(|| from_wide(&buf))
}

/// The GUID in the volume name, without braces. Stable across drive letters, which is
/// what `nodh backup --auto` matches a drive by.
pub fn volume_uuid(path: &Path) -> Option<String> {
    let name = volume_name(path)?;
    let text = name.to_string_lossy();
    let start = text.find('{')? + 1;
    let end = text[start..].find('}')? + start;
    Some(text[start..end].to_owned())
}

/// Runs `IOCTL_STORAGE_QUERY_PROPERTY` for `property` on the volume holding `path`, and
/// returns the raw answer.
///
/// The volume is opened with no access rights, which the query allows and which needs
/// no administrator rights.
fn query_property(path: &Path, property: STORAGE_PROPERTY_ID) -> Option<Vec<u8>> {
    let name = volume_name(path)?;
    // `\\?\Volume{…}\` names the root folder; without the backslash it names the device.
    let device = name.to_string_lossy().trim_end_matches('\\').to_owned();
    let file = OpenOptions::new()
        .access_mode(0)
        .share_mode(SHARE_ALL)
        .open(&device)
        .ok()?;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: property,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut out = vec![0u8; 1024];
    let mut returned = 0u32;
    // SAFETY: the handle is open while `file` lives; `query` and `out` are live buffers
    // of the sizes passed, and no OVERLAPPED is used, so the call completes before it
    // returns.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            u32::try_from(std::mem::size_of::<STORAGE_PROPERTY_QUERY>()).ok()?,
            out.as_mut_ptr().cast(),
            u32::try_from(out.len()).ok()?,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    out.truncate(usize::try_from(returned).ok()?);
    Some(out)
}

/// Copies a C struct out of the start of `bytes`, if they are long enough.
fn read_struct<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() < std::mem::size_of::<T>() {
        return None;
    }
    // SAFETY: the length is checked above, `read_unaligned` needs no alignment, and `T`
    // is a plain C struct for which any byte pattern the OS wrote is valid.
    Some(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

/// Whether the disk holding `path` spins: it "incurs a seek penalty". `true` when it
/// cannot tell, the lower-concurrency guess, as on the other OSes.
pub fn is_rotational(path: &Path) -> bool {
    query_property(path, StorageDeviceSeekPenaltyProperty)
        .and_then(|bytes| read_struct::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(&bytes))
        .is_none_or(|d| d.IncursSeekPenalty)
}

/// Whether the disk holding `path` is internal. A USB, SD or MMC bus, or removable
/// media, means external. `GetDriveTypeW` alone is not enough: a USB hard disk reports
/// itself as fixed.
pub fn is_internal(path: &Path) -> Option<bool> {
    let bytes = query_property(path, StorageDeviceProperty)?;
    let desc = read_struct::<STORAGE_DEVICE_DESCRIPTOR>(&bytes)?;
    let external =
        desc.RemovableMedia || [BusTypeUsb, BusTypeSd, BusTypeMmc].contains(&desc.BusType);
    Some(!external)
}
