//! File operations on Windows that need a call to Windows itself. All of them work on a
//! handle the caller already holds.
//!
//! **No function here takes a path.** An object is opened by one name inside a folder whose
//! handle the caller gives, and that name can hold no separator, no drive, no stream and no
//! `..`. So nothing here can reach a place its caller could not reach already.
//!
//! - [`open_dir_at`]: one folder inside an opened folder, never through a link or a junction.
//! - [`open_for_change_at`]: one object inside an opened folder, opened as itself (a link is
//!   opened as a link), with the right to rename or delete it.
//! - [`info`]: what an opened object is: its volume, its file index, its kind.
//! - [`is_volume_mount_point`]: whether an opened junction is a folder that a volume is
//!   mounted in. Reads what the junction says and opens nothing.
//! - [`open_file_for_write_check_at`] and [`open_file_for_read_at`]: one file inside an opened
//!   folder, to ask whether a program is running from it. Nothing is written.
//! - [`rename_no_replace`]: one rename by handle that fails when the new name is taken.
//! - [`delete`]: removes one opened object. A folder must be empty.
//!
//! **Why these calls** (from Microsoft's documentation, read on 2026-12-25):
//!
//! - The rename is `NtSetInformationFile` with `FileRenameInformation` and a
//!   `FILE_RENAME_INFORMATION` whose `ReplaceIfExists` is `FALSE`: "Set to FALSE if the rename
//!   operation should fail if a file with the given name already exists." `RootDirectory` is
//!   the handle of the folder the object goes into and `FileName` is one simple name. That is
//!   the third form the page describes: "A relative file name. In this case, the
//!   RootDirectory member contains a handle to the target directory for the rename operation.
//!   The file name itself must be a simple file name." The same page says: "A file or
//!   directory can only be renamed within a volume", so this call never copies, and "A
//!   directory cannot be renamed if it or any of its subdirectories contains a file that has
//!   open handles."
//! - Not used, and why. `SetFileInformationByHandle` with `FileRenameInfo` is the same
//!   operation behind a Win32 function, and its page allows a `RootDirectory` for a relative
//!   name. On the test machine (Windows 11) it answered `ERROR_INVALID_PARAMETER` for every
//!   call with a folder handle and a simple name, so the native call is used. The Win32 form
//!   without a folder handle takes a full path, and nothing here takes a path.
//!   `FileRenameInformationEx` adds flags that are all about replacing or about storage
//!   reserves, and nothing here ever replaces.
//! - The delete is `SetFileInformationByHandle` with `FileDispositionInfoEx` and the flags
//!   `DELETE`, `POSIX_SEMANTICS` and `IGNORE_READONLY_ATTRIBUTE`: the name goes away when the
//!   handle is closed, and a read-only file can be removed.
//! - An object is opened below a folder handle with `NtCreateFile`, whose `OBJECT_ATTRIBUTES`
//!   has a `RootDirectory`. The Win32 `CreateFileW` has no such argument. The option
//!   `FILE_OPEN_REPARSE_POINT` opens a link or a junction itself, never what it points to.
//! - A folder that a volume is mounted in has the same tag as a junction
//!   (`IO_REPARSE_TAG_MOUNT_POINT`), and the number of the volume its handle reports is the
//!   one of the folder, not of the mounted volume (seen on the test machine with a virtual
//!   disk, 2026-12-25). What tells the two apart is the name the junction stores: a mounted
//!   folder names a volume, `\??\Volume{...}\`. `FSCTL_GET_REPARSE_POINT` reads that name
//!   from the opened junction itself, by its handle. Nothing behind it is opened.
//!
//! **The permit.** The two functions that change something take a `MutationPermit`. This crate
//! cannot know which folders a permit is for: `spidercleaner-fsops` checks that against its
//! root before it calls. A debug build has these functions, because the test sandbox of a
//! development build moves files too. It still has no way to a real folder: `FsRoot::open_real`
//! is not part of a debug build, and the start of a program (`sys`) is not either.
//!
//! Errors are the error codes of Windows (`GetLastError`), as numbers.

use spidercleaner_core::MutationPermit;
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT,
    FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, FileRenameInformation, NtCreateFile,
    NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    GetLastError, HANDLE, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_TAG_INFO, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO_EX, FILE_GENERIC_READ, FILE_READ_ATTRIBUTES, FILE_RENAME_INFO,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_DATA,
    FileAttributeTagInfo, FileDispositionInfoEx, GetFileInformationByHandle,
    GetFileInformationByHandleEx, SYNCHRONIZE, SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};

/// `ERROR_INVALID_NAME`: what the functions here answer for a name they do not take.
pub const ERROR_INVALID_NAME: u32 = 123;
/// `ERROR_INVALID_PARAMETER`.
const ERROR_INVALID_PARAMETER: u32 = 87;

/// The longest name of one entry on NTFS, in UTF-16 units.
const MAX_NAME_UNITS: usize = 255;

/// `IO_REPARSE_TAG_MOUNT_POINT`: a junction, and a folder that a volume is mounted in.
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
/// `FSCTL_GET_REPARSE_POINT`.
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
/// `MAXIMUM_REPARSE_DATA_BUFFER_SIZE`: no reparse point holds more.
const MAX_REPARSE_BYTES: u32 = 16 * 1024;

/// What an opened object is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandleInfo {
    /// The serial number of the volume the object lies on.
    pub volume_serial: u32,
    /// The number of the object on its volume. With the serial number it names the object.
    pub file_index: u64,
    /// The attribute bits (`FILE_ATTRIBUTE_...`).
    pub attributes: u32,
    /// The kind of reparse point. Zero for an object that is none.
    pub reparse_tag: u32,
    /// How many names the object has.
    pub links: u32,
}

impl HandleInfo {
    /// A link, a junction, a mount point or anything else Windows resolves on the way through
    /// a path. Never followed here.
    pub fn is_reparse_point(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    pub fn is_directory(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY != 0
    }
}

/// One name as UTF-16, without an ending NUL. Refused: an empty name, `.` and `..`, a
/// separator, a colon (it would name another stream of a file, or a drive), a NUL, and a name
/// longer than an entry can be.
///
/// Everything else is taken as it is written. `NtCreateFile` does not change a name the way
/// the Win32 functions do (a dot at the end, a device name), so a name read from a listing
/// opens exactly that entry.
fn one_name(name: &OsStr) -> Result<Vec<u16>, u32> {
    let wide: Vec<u16> = name.encode_wide().collect();
    let dot = u16::from(b'.');
    let structural = |unit: &u16| {
        [b'\\', b'/', b':', 0]
            .iter()
            .any(|bad| *unit == u16::from(*bad))
    };
    if wide.is_empty()
        || wide.len() > MAX_NAME_UNITS
        || wide == [dot]
        || wide == [dot, dot]
        || wide.iter().any(structural)
    {
        return Err(ERROR_INVALID_NAME);
    }
    Ok(wide)
}

fn last_error() -> u32 {
    // SAFETY: reads the calling thread's last error code. No argument, no pointer.
    unsafe { GetLastError() }
}

/// Opens `name` inside `parent` as the object itself.
fn open_at(
    parent: BorrowedHandle<'_>,
    name: &OsStr,
    access: u32,
    share: u32,
    options: u32,
) -> Result<OwnedHandle, u32> {
    let wide = one_name(name)?;
    let bytes = u16::try_from(wide.len() * 2).map_err(|_| ERROR_INVALID_NAME)?;
    let unicode = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_ptr().cast_mut(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: u32::try_from(size_of::<OBJECT_ATTRIBUTES>())
            .map_err(|_| ERROR_INVALID_PARAMETER)?,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &raw const unicode,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: ptr::null(),
        SecurityQualityOfService: ptr::null(),
    };
    let mut handle: HANDLE = ptr::null_mut();
    let mut status_block = IO_STATUS_BLOCK::default();
    // SAFETY: `handle` and `status_block` are valid places for the results and live past the
    // call. `attributes` has its size set, its root is an open handle that the borrow keeps
    // open, and its name points at `unicode`, whose buffer is `wide`: `bytes` bytes of UTF-16
    // that live past the call and are only read. The null pointers mean "no allocation size"
    // and "no extended attributes", with a length of zero. `FILE_OPEN` never creates anything.
    let status = unsafe {
        NtCreateFile(
            &raw mut handle,
            access,
            &raw const attributes,
            &raw mut status_block,
            ptr::null(),
            0,
            share,
            FILE_OPEN,
            options | FILE_OPEN_REPARSE_POINT,
            ptr::null(),
            0,
        )
    };
    if status < 0 {
        // SAFETY: turns a status number into an error number. No pointer.
        return Err(unsafe { RtlNtStatusToDosError(status) });
    }
    if handle.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the call succeeded, so `handle` is a new open handle that nothing else owns. It
    // is closed exactly once, by the value made here.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Opens the folder `name` inside `parent` for reading and listing.
///
/// A link or a junction under that name is opened as itself, not as its target: the caller
/// asks [`info`] and refuses a reparse point. A file under that name is an error
/// (`ERROR_DIRECTORY`).
///
/// With `share_delete` false, nobody can rename or delete the folder while the handle is open,
/// and so none of the folders above it either. That is what a handle kept for later work
/// needs. `share_delete` true is for a folder the caller itself holds open for deleting.
pub fn open_dir_at(
    parent: BorrowedHandle<'_>,
    name: &OsStr,
    share_delete: bool,
) -> Result<OwnedHandle, u32> {
    let mut share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    if share_delete {
        share |= FILE_SHARE_DELETE;
    }
    open_at(
        parent,
        name,
        FILE_GENERIC_READ | FILE_TRAVERSE,
        share,
        FILE_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_FOR_BACKUP_INTENT,
    )
}

/// Opens `name` inside `parent`, whatever it is, with the right to rename or delete it and to
/// ask what it is. A link is opened as a link.
///
/// While the handle is open nobody else can rename or delete the object. If another program
/// holds it open in a way that forbids this, the answer is `ERROR_SHARING_VIOLATION` (32) and
/// nothing is opened.
pub fn open_for_change_at(parent: BorrowedHandle<'_>, name: &OsStr) -> Result<OwnedHandle, u32> {
    open_at(
        parent,
        name,
        DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_FOR_BACKUP_INTENT,
    )
}

/// Opens the file `name` inside `parent` with the right to write, and writes nothing. The
/// caller closes the handle at once: the open itself is the question.
///
/// Windows does not let a file be opened for writing while a program runs from it (an `.exe`
/// or a loaded `.dll` is mapped as an image, without an open handle), or while another program
/// holds it open and does not share writing: `ERROR_SHARING_VIOLATION` (32). That is the only
/// way to see a running program by the file itself. Seen on the test machine (Windows 11) on
/// 2026-12-25: a running copy of `ping.exe` answers 32, and after it ended the open works.
///
/// What it cannot see: a file with the read-only attribute, or one the user may not write,
/// answers `ERROR_ACCESS_DENIED` (5) whether a program runs from it or not. The caller decides
/// about those. A folder under that name also answers 5.
///
/// Others may go on reading, writing, renaming and deleting while the handle is open.
pub fn open_file_for_write_check_at(
    parent: BorrowedHandle<'_>,
    name: &OsStr,
) -> Result<OwnedHandle, u32> {
    open_at(
        parent,
        name,
        FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        FILE_SYNCHRONOUS_IO_NONALERT | FILE_NON_DIRECTORY_FILE,
    )
}

/// Opens the file `name` inside `parent` for reading. A link is opened as a link. Others may
/// go on reading, writing, renaming and deleting. A folder under that name is an error.
pub fn open_file_for_read_at(parent: BorrowedHandle<'_>, name: &OsStr) -> Result<OwnedHandle, u32> {
    open_at(
        parent,
        name,
        FILE_GENERIC_READ,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        FILE_SYNCHRONOUS_IO_NONALERT | FILE_NON_DIRECTORY_FILE,
    )
}

/// Opens `name` inside `parent`, whatever it is, only to ask what it is ([`info`]). A link is
/// opened as a link. Nobody is kept from anything while the handle is open.
pub fn open_for_look_at(parent: BorrowedHandle<'_>, name: &OsStr) -> Result<OwnedHandle, u32> {
    open_at(
        parent,
        name,
        FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_FOR_BACKUP_INTENT,
    )
}

/// What the opened object is. Reads only.
pub fn info(object: BorrowedHandle<'_>) -> Result<HandleInfo, u32> {
    let mut basic = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `object` is an open handle that the borrow keeps open, and `basic` is a valid,
    // writable structure of the kind this function fills.
    let ok = unsafe { GetFileInformationByHandle(object.as_raw_handle(), &raw mut basic) };
    if ok == 0 {
        return Err(last_error());
    }
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    let size =
        u32::try_from(size_of::<FILE_ATTRIBUTE_TAG_INFO>()).map_err(|_| ERROR_INVALID_PARAMETER)?;
    // SAFETY: `object` is an open handle. `tag` is a valid, writable structure of exactly the
    // kind this information class fills, and `size` is its size.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            object.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut tag).cast::<c_void>(),
            size,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(HandleInfo {
        volume_serial: basic.dwVolumeSerialNumber,
        file_index: (u64::from(basic.nFileIndexHigh) << 32) | u64::from(basic.nFileIndexLow),
        attributes: tag.FileAttributes,
        reparse_tag: if tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            tag.ReparseTag
        } else {
            0
        },
        links: basic.nNumberOfLinks,
    })
}

/// Whether the name a junction stores is the name of a volume (`\??\Volume{...}\`), which is
/// what a folder has that a volume is mounted in. `data` is what `FSCTL_GET_REPARSE_POINT`
/// gave for a reparse point with the tag of a junction: eight bytes of header, then the
/// offset and the length of the stored name, both in bytes, then of the shown name, then the
/// names. `None` when the bytes are not laid out like that. Plain code.
fn names_a_volume(data: &[u8]) -> Option<bool> {
    const PATHS_AT: usize = 16;
    let number = |at: usize| -> Option<usize> {
        let bytes = data.get(at..at + 2)?;
        Some(usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
    };
    let start = PATHS_AT.checked_add(number(8)?)?;
    let end = start.checked_add(number(10)?)?;
    let name: Vec<u16> = data
        .get(start..end)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect();
    let name = String::from_utf16_lossy(&name).to_ascii_lowercase();
    Some(name.starts_with("\\??\\volume{") || name.starts_with("\\\\?\\volume{"))
}

/// Whether the opened `object` is a folder that a volume is mounted in. False for everything
/// that is no junction, and for a junction that names a folder. Reads only, and only the
/// opened object itself: what the junction points to is not opened.
///
/// `object` must be opened as itself ([`open_for_look_at`] and the other functions here do
/// that). An answer that cannot be read is an error, never "no".
pub fn is_volume_mount_point(object: BorrowedHandle<'_>) -> Result<bool, u32> {
    if info(object)?.reparse_tag != IO_REPARSE_TAG_MOUNT_POINT {
        return Ok(false);
    }
    // Whole words, so that the buffer is aligned for the structure Windows writes into it.
    let mut words = vec![0u64; MAX_REPARSE_BYTES as usize / 8];
    let mut written = 0u32;
    // SAFETY: `object` is an open handle that the borrow keeps open. This request takes no
    // input (a null pointer with length zero). `words` is a writable buffer of
    // `MAX_REPARSE_BYTES` bytes that lives past the call, and `written` is a valid place for
    // the count. The handle was opened for synchronous work, so no overlapped structure is
    // given and the call has finished when it returns.
    let ok = unsafe {
        DeviceIoControl(
            object.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            ptr::null(),
            0,
            words.as_mut_ptr().cast::<c_void>(),
            MAX_REPARSE_BYTES,
            &raw mut written,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let data = bytes
        .get(..written as usize)
        .ok_or(ERROR_INVALID_PARAMETER)?;
    names_a_volume(data).ok_or(ERROR_INVALID_PARAMETER)
}

/// The bytes of a rename request that names `to_dir` and `name` and never replaces, in a
/// buffer aligned like the structure. Plain code: the layout comes from the declaration.
/// (`FILE_RENAME_INFO` of the Win32 headers and `FILE_RENAME_INFORMATION` of the native ones
/// are the same structure.)
fn rename_buffer(to_dir: HANDLE, name: &[u16]) -> Result<(Vec<u64>, u32), u32> {
    let name_bytes = u32::try_from(name.len() * 2).map_err(|_| ERROR_INVALID_NAME)?;
    let root_at = std::mem::offset_of!(FILE_RENAME_INFO, RootDirectory);
    let length_at = std::mem::offset_of!(FILE_RENAME_INFO, FileNameLength);
    let name_at = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    // The header, the name, and an ending NUL that the length does not count.
    let used = name_at + name.len() * 2 + 2;
    let total = used.max(size_of::<FILE_RENAME_INFO>()).next_multiple_of(8);
    let mut bytes = vec![0u8; total];
    // The first field stays zero: `ReplaceIfExists = FALSE`.
    let root = (to_dir as usize).to_ne_bytes();
    bytes[root_at..root_at + root.len()].copy_from_slice(&root);
    bytes[length_at..length_at + 4].copy_from_slice(&name_bytes.to_ne_bytes());
    for (i, unit) in name.iter().enumerate() {
        let at = name_at + i * 2;
        bytes[at..at + 2].copy_from_slice(&unit.to_ne_bytes());
    }
    let words = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| u64::from_ne_bytes(*chunk))
        .collect();
    let size = u32::try_from(total).map_err(|_| ERROR_INVALID_NAME)?;
    Ok((words, size))
}

/// Gives the opened `object` the name `name` inside the opened folder `to_dir`, with one
/// rename that never replaces anything: when the name is taken, also in another letter case,
/// the answer is `ERROR_ALREADY_EXISTS` (183) and nothing has changed. Windows renames only inside one
/// volume (`ERROR_NOT_SAME_DEVICE`, 17, otherwise). Nothing is ever copied.
///
/// `object` must come from [`open_for_change_at`].
pub fn rename_no_replace(
    _permit: &MutationPermit,
    object: BorrowedHandle<'_>,
    to_dir: BorrowedHandle<'_>,
    name: &OsStr,
) -> Result<(), u32> {
    let wide = one_name(name)?;
    let (buffer, size) = rename_buffer(to_dir.as_raw_handle(), &wide)?;
    let mut status_block = IO_STATUS_BLOCK::default();
    // SAFETY: `object` is an open handle with the right to delete. `status_block` is a valid
    // place for the result. `buffer` is `size` bytes, aligned for and laid out as a
    // `FILE_RENAME_INFORMATION` followed by its name, lives past the call and is only read.
    // The folder handle in it is kept open by the borrow. The handle was opened for
    // synchronous work, so the call has finished when it returns.
    let status = unsafe {
        NtSetInformationFile(
            object.as_raw_handle(),
            &raw mut status_block,
            buffer.as_ptr().cast::<c_void>(),
            size,
            FileRenameInformation,
        )
    };
    if status < 0 {
        // SAFETY: turns a status number into an error number. No pointer.
        return Err(unsafe { RtlNtStatusToDosError(status) });
    }
    Ok(())
}

/// Removes the opened `object`: a file, an empty folder, or a link as a link. The name is gone
/// when the caller closes the handle. A folder that holds anything gives
/// `ERROR_DIR_NOT_EMPTY` (145) and stays. A read-only file is removed too.
///
/// `object` must come from [`open_for_change_at`].
pub fn delete(_permit: &MutationPermit, object: BorrowedHandle<'_>) -> Result<(), u32> {
    let disposition = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    let size = u32::try_from(size_of::<FILE_DISPOSITION_INFO_EX>())
        .map_err(|_| ERROR_INVALID_PARAMETER)?;
    // SAFETY: `object` is an open handle with the right to delete. `disposition` is a valid
    // structure of exactly the kind this information class reads, and `size` is its size.
    let ok = unsafe {
        SetFileInformationByHandle(
            object.as_raw_handle(),
            FileDispositionInfoEx,
            (&raw const disposition).cast::<c_void>(),
            size,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsHandle;
    use std::path::Path;

    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_SHARING_VIOLATION: u32 = 32;
    const ERROR_DIR_NOT_EMPTY: u32 = 145;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const ERROR_DIRECTORY: u32 = 267;
    /// `FILE_FLAG_BACKUP_SEMANTICS`: what lets a folder be opened as a file.
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;

    fn permit() -> MutationPermit {
        BuildSafety::current(DEV_IDENTIFIER).sandbox_permit()
    }

    fn open_folder(path: &Path) -> fs::File {
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(BACKUP_SEMANTICS)
            .open(path)
            .unwrap()
    }

    fn junction(target: &Path, link: &Path) {
        let system = std::env::var_os("SystemRoot").unwrap();
        let done = std::process::Command::new(Path::new(&system).join("System32").join("cmd.exe"))
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    #[test]
    fn only_one_plain_name_is_taken() {
        for bad in [
            "",
            ".",
            "..",
            "a\\b",
            "a/b",
            "..\\x",
            "C:",
            "C:\\x",
            "file:stream",
            "a\0b",
            &"x".repeat(256),
        ] {
            assert_eq!(
                one_name(OsStr::new(bad)),
                Err(ERROR_INVALID_NAME),
                "{bad:?}"
            );
        }
        for good in ["a", "a.b", "...", "name.", "nul", "a b", &"x".repeat(255)] {
            assert!(one_name(OsStr::new(good)).is_ok(), "{good:?}");
        }
    }

    #[test]
    fn the_rename_buffer_never_asks_to_replace() {
        let name: Vec<u16> = "new".encode_utf16().collect();
        let (words, size) = rename_buffer(0x1234 as HANDLE, &name).unwrap();
        assert_eq!(size as usize, words.len() * 8);
        assert!(size as usize >= size_of::<FILE_RENAME_INFO>());
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        // The union at the start is `ReplaceIfExists` or `Flags`: all four bytes are zero.
        assert_eq!(&bytes[..4], &[0, 0, 0, 0]);
        let root_at = std::mem::offset_of!(FILE_RENAME_INFO, RootDirectory);
        let mut root = [0u8; size_of::<usize>()];
        root.copy_from_slice(&bytes[root_at..root_at + size_of::<usize>()]);
        assert_eq!(usize::from_ne_bytes(root), 0x1234);
        let length_at = std::mem::offset_of!(FILE_RENAME_INFO, FileNameLength);
        assert_eq!(&bytes[length_at..length_at + 4], &6u32.to_ne_bytes());
        let name_at = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
        assert_eq!(
            &bytes[name_at..name_at + 8],
            &[b'n', 0, b'e', 0, b'w', 0, 0, 0]
        );
    }

    #[test]
    fn an_object_is_opened_by_one_name_below_a_handle_and_never_through_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path();
        fs::create_dir_all(top.join("real").join("inner")).unwrap();
        fs::write(top.join("file"), b"x").unwrap();
        junction(&top.join("real"), &top.join("link"));
        let parent = open_folder(top);

        let real = open_dir_at(parent.as_handle(), OsStr::new("real"), false).unwrap();
        let real_info = info(real.as_handle()).unwrap();
        assert!(real_info.is_directory() && !real_info.is_reparse_point());
        // Letter case is ignored, as everywhere on Windows, and it is the same object.
        let again = open_dir_at(parent.as_handle(), OsStr::new("REAL"), false).unwrap();
        let again_info = info(again.as_handle()).unwrap();
        assert_eq!(
            (again_info.volume_serial, again_info.file_index),
            (real_info.volume_serial, real_info.file_index)
        );
        // One level further down, from the handle just opened.
        let inner = open_dir_at(real.as_handle(), OsStr::new("inner"), false).unwrap();
        assert!(info(inner.as_handle()).unwrap().is_directory());

        // The junction is opened as itself and says what it is.
        let link = open_dir_at(parent.as_handle(), OsStr::new("link"), false).unwrap();
        let link_info = info(link.as_handle()).unwrap();
        assert!(link_info.is_reparse_point());
        assert_ne!(link_info.reparse_tag, 0);
        assert_ne!(link_info.file_index, real_info.file_index);

        assert_eq!(
            open_dir_at(parent.as_handle(), OsStr::new("file"), false).unwrap_err(),
            ERROR_DIRECTORY
        );
        assert_eq!(
            open_dir_at(parent.as_handle(), OsStr::new("missing"), false).unwrap_err(),
            ERROR_FILE_NOT_FOUND
        );
        for bad in ["real\\inner", "..", "file:stream", "C:\\Windows"] {
            assert_eq!(
                open_dir_at(parent.as_handle(), OsStr::new(bad), false).unwrap_err(),
                ERROR_INVALID_NAME,
                "{bad}"
            );
            assert_eq!(
                open_for_change_at(parent.as_handle(), OsStr::new(bad)).unwrap_err(),
                ERROR_INVALID_NAME,
                "{bad}"
            );
        }
    }

    #[test]
    fn a_rename_by_handle_moves_and_never_replaces() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path();
        fs::create_dir_all(top.join("from").join("tree").join("deep")).unwrap();
        fs::write(
            top.join("from").join("tree").join("deep").join("f"),
            b"data",
        )
        .unwrap();
        fs::create_dir(top.join("to")).unwrap();
        fs::write(top.join("to").join("taken"), b"keep").unwrap();
        fs::create_dir(top.join("to").join("Folder")).unwrap();
        let from = open_folder(&top.join("from"));
        let to = open_folder(&top.join("to"));
        let p = permit();

        let tree = open_for_change_at(from.as_handle(), OsStr::new("tree")).unwrap();
        let before = info(tree.as_handle()).unwrap();
        for taken in ["taken", "TAKEN", "folder"] {
            assert_eq!(
                rename_no_replace(&p, tree.as_handle(), to.as_handle(), OsStr::new(taken))
                    .unwrap_err(),
                ERROR_ALREADY_EXISTS,
                "{taken}"
            );
        }
        assert_eq!(fs::read(top.join("to").join("taken")).unwrap(), b"keep");
        assert!(top.join("from").join("tree").is_dir());
        for bad in ["a\\b", "..", "x:y", ""] {
            assert_eq!(
                rename_no_replace(&p, tree.as_handle(), to.as_handle(), OsStr::new(bad))
                    .unwrap_err(),
                ERROR_INVALID_NAME
            );
        }
        rename_no_replace(&p, tree.as_handle(), to.as_handle(), OsStr::new("moved")).unwrap();
        let after = info(tree.as_handle()).unwrap();
        assert_eq!(after.file_index, before.file_index);
        drop(tree);
        assert!(!top.join("from").join("tree").exists());
        assert_eq!(
            fs::read(top.join("to").join("moved").join("deep").join("f")).unwrap(),
            b"data"
        );
    }

    #[test]
    fn a_file_another_handle_holds_is_not_opened_for_change() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path();
        fs::write(top.join("held"), b"x").unwrap();
        let parent = open_folder(top);
        // An ordinary open: others may read and write, and may not rename or delete.
        let holder = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(top.join("held"))
            .unwrap();
        assert_eq!(
            open_for_change_at(parent.as_handle(), OsStr::new("held")).unwrap_err(),
            ERROR_SHARING_VIOLATION
        );
        drop(holder);
        assert!(open_for_change_at(parent.as_handle(), OsStr::new("held")).is_ok());
    }

    /// A copy of a program of Windows that runs for some seconds and changes nothing.
    fn running_copy(dir: &Path, name: &str) -> std::process::Child {
        let system = std::env::var_os("SystemRoot").unwrap();
        let exe = dir.join(name);
        fs::copy(Path::new(&system).join("System32").join("ping.exe"), &exe).unwrap();
        std::process::Command::new(&exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_file_a_program_runs_from_is_not_opened_for_writing() {
        const ERROR_ACCESS_DENIED: u32 = 5;
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path();
        fs::write(top.join("data.txt"), b"data").unwrap();
        fs::create_dir(top.join("folder")).unwrap();
        let parent = open_folder(top);
        let mut child = running_copy(top, "tool.exe");

        assert_eq!(
            open_file_for_write_check_at(parent.as_handle(), OsStr::new("tool.exe")).unwrap_err(),
            ERROR_SHARING_VIOLATION
        );
        // Reading it is allowed, and so is a look.
        assert!(open_file_for_read_at(parent.as_handle(), OsStr::new("tool.exe")).is_ok());
        let look = open_for_look_at(parent.as_handle(), OsStr::new("tool.exe")).unwrap();
        assert!(!info(look.as_handle()).unwrap().is_directory());
        drop(look);
        // A file nobody runs or holds opens, and nothing is written to it.
        drop(open_file_for_write_check_at(parent.as_handle(), OsStr::new("data.txt")).unwrap());
        assert_eq!(fs::read(top.join("data.txt")).unwrap(), b"data");
        // A folder is no file.
        assert_eq!(
            open_file_for_write_check_at(parent.as_handle(), OsStr::new("folder")).unwrap_err(),
            ERROR_ACCESS_DENIED
        );
        assert!(
            info(
                open_for_look_at(parent.as_handle(), OsStr::new("folder"))
                    .unwrap()
                    .as_handle()
            )
            .unwrap()
            .is_directory()
        );

        child.kill().unwrap();
        child.wait().unwrap();
        // The image is released a moment after the program ended.
        let begin = std::time::Instant::now();
        while open_file_for_write_check_at(parent.as_handle(), OsStr::new("tool.exe")).is_err() {
            assert!(begin.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    #[test]
    fn a_read_only_file_cannot_be_asked_by_a_write_open() {
        const ERROR_ACCESS_DENIED: u32 = 5;
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path();
        fs::write(top.join("readonly"), b"x").unwrap();
        let mut perms = fs::metadata(top.join("readonly")).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(top.join("readonly"), perms.clone()).unwrap();
        let parent = open_folder(top);
        assert_eq!(
            open_file_for_write_check_at(parent.as_handle(), OsStr::new("readonly")).unwrap_err(),
            ERROR_ACCESS_DENIED
        );
        assert!(open_file_for_read_at(parent.as_handle(), OsStr::new("readonly")).is_ok());
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(top.join("readonly"), perms).unwrap();
    }

    #[test]
    fn a_delete_by_handle_takes_one_object_and_a_link_as_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path();
        fs::create_dir_all(top.join("full").join("sub")).unwrap();
        fs::create_dir(top.join("target")).unwrap();
        fs::write(top.join("target").join("keep"), b"keep").unwrap();
        junction(&top.join("target"), &top.join("link"));
        fs::write(top.join("readonly"), b"x").unwrap();
        let mut perms = fs::metadata(top.join("readonly")).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(top.join("readonly"), perms).unwrap();
        let parent = open_folder(top);
        let p = permit();

        let full = open_for_change_at(parent.as_handle(), OsStr::new("full")).unwrap();
        assert_eq!(
            delete(&p, full.as_handle()).unwrap_err(),
            ERROR_DIR_NOT_EMPTY
        );
        drop(full);
        assert!(top.join("full").join("sub").is_dir());

        let link = open_for_change_at(parent.as_handle(), OsStr::new("link")).unwrap();
        assert!(info(link.as_handle()).unwrap().is_reparse_point());
        delete(&p, link.as_handle()).unwrap();
        drop(link);
        assert!(!top.join("link").exists());
        assert_eq!(fs::read(top.join("target").join("keep")).unwrap(), b"keep");

        let readonly = open_for_change_at(parent.as_handle(), OsStr::new("readonly")).unwrap();
        delete(&p, readonly.as_handle()).unwrap();
        drop(readonly);
        assert!(!top.join("readonly").exists());
    }

    /// What `FSCTL_GET_REPARSE_POINT` gives for a junction that stores `stored`.
    fn junction_data(stored: &str) -> Vec<u8> {
        let name: Vec<u8> = stored.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let length = u16::try_from(name.len()).unwrap();
        let mut data = Vec::new();
        data.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        data.extend_from_slice(&(length + 12).to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        // The stored name at 0, the shown name (empty) behind it and its ending NUL.
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&length.to_le_bytes());
        data.extend_from_slice(&(length + 2).to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&name);
        data.extend_from_slice(&[0, 0, 0, 0]);
        data
    }

    #[test]
    fn a_junction_that_names_a_volume_is_a_mounted_folder() {
        for volume in [
            r"\??\Volume{6f1a9c2e-0000-0000-0000-100000000000}\",
            r"\??\VOLUME{6F1A9C2E-0000-0000-0000-100000000000}\",
            r"\\?\Volume{6f1a9c2e-0000-0000-0000-100000000000}\",
        ] {
            assert_eq!(
                names_a_volume(&junction_data(volume)),
                Some(true),
                "{volume}"
            );
        }
        for folder in [
            r"\??\C:\Users\someone\target",
            r"\??\D:\",
            r"\??\C:\Volume{x}",
        ] {
            assert_eq!(
                names_a_volume(&junction_data(folder)),
                Some(false),
                "{folder}"
            );
        }
        // Bytes that are too short, or whose lengths point past the end, are no answer.
        let whole = junction_data(r"\??\Volume{6f1a9c2e-0000-0000-0000-100000000000}\");
        for cut in [0, 7, 11, 15, 20] {
            assert_eq!(names_a_volume(&whole[..cut]), None, "{cut} bytes");
        }
        let mut long = whole.clone();
        long[10..12].copy_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(names_a_volume(&long), None);
    }

    #[test]
    fn a_junction_to_a_folder_and_a_plain_folder_are_no_mounted_volume() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path();
        fs::create_dir(top.join("target")).unwrap();
        fs::write(top.join("file"), b"x").unwrap();
        junction(&top.join("target"), &top.join("link"));
        let parent = open_folder(top);
        for name in ["target", "file", "link"] {
            let object = open_for_look_at(parent.as_handle(), OsStr::new(name)).unwrap();
            assert_eq!(
                is_volume_mount_point(object.as_handle()),
                Ok(false),
                "{name}"
            );
        }
        let link = open_for_look_at(parent.as_handle(), OsStr::new("link")).unwrap();
        assert_eq!(
            info(link.as_handle()).unwrap().reparse_tag,
            IO_REPARSE_TAG_MOUNT_POINT
        );
    }

    /// Needs a folder that a volume is mounted in, which a test cannot make without the
    /// rights of an administrator and a spare volume. A run that has one names the folder
    /// that holds it in `SPIDERCLEANER_TEST_SPLIT_ROOT`: `other` in it is the mounted
    /// folder. Without the variable the test does nothing and says so.
    #[test]
    fn a_mounted_folder_is_told_from_a_junction() {
        let Some(split) = std::env::var_os("SPIDERCLEANER_TEST_SPLIT_ROOT") else {
            eprintln!(
                "SPIDERCLEANER_TEST_SPLIT_ROOT is not set: the mounted-folder test did not run"
            );
            return;
        };
        let parent = open_folder(Path::new(&split));
        let mounted = open_for_look_at(parent.as_handle(), OsStr::new("other")).unwrap();
        let seen = info(mounted.as_handle()).unwrap();
        assert_eq!(seen.reparse_tag, IO_REPARSE_TAG_MOUNT_POINT);
        // The handle of the mounted folder reports the volume of the folder, not the mounted
        // one. That is why the stored name is read.
        assert_eq!(
            seen.volume_serial,
            info(parent.as_handle()).unwrap().volume_serial
        );
        assert_eq!(is_volume_mount_point(mounted.as_handle()), Ok(true));
        println!("the mounted-folder test ran");
    }

    /// Needs a second volume, which a test cannot make without changing the machine. A run
    /// that has one names a folder on it in `SPIDERCLEANER_TEST_SECOND_VOLUME` (for example a
    /// virtual disk that is attached for the run and detached afterwards). Without the
    /// variable the test does nothing and says so.
    #[test]
    fn a_rename_to_another_volume_is_refused_and_nothing_is_copied() {
        const ERROR_NOT_SAME_DEVICE: u32 = 17;
        let Some(second) = std::env::var_os("SPIDERCLEANER_TEST_SECOND_VOLUME") else {
            eprintln!(
                "SPIDERCLEANER_TEST_SECOND_VOLUME is not set: the second-volume test did not run"
            );
            return;
        };
        let here = tempfile::tempdir().unwrap();
        let there = tempfile::tempdir_in(Path::new(&second)).unwrap();
        let from_dir = open_folder(here.path());
        let to_dir = open_folder(there.path());
        assert_ne!(
            info(from_dir.as_handle()).unwrap().volume_serial,
            info(to_dir.as_handle()).unwrap().volume_serial,
            "the named folder is on the volume of the temporary folder"
        );
        fs::write(here.path().join("file.txt"), b"here").unwrap();
        fs::create_dir_all(here.path().join("folder").join("sub")).unwrap();
        fs::write(here.path().join("folder").join("sub").join("a"), b"a").unwrap();
        fs::write(there.path().join("back.txt"), b"there").unwrap();
        let p = permit();

        // Out of the volume: a file and a folder. Refused, and both stay.
        for name in ["file.txt", "folder"] {
            let object = open_for_change_at(from_dir.as_handle(), OsStr::new(name)).unwrap();
            assert_eq!(
                rename_no_replace(&p, object.as_handle(), to_dir.as_handle(), OsStr::new(name)),
                Err(ERROR_NOT_SAME_DEVICE),
                "{name}"
            );
            drop(object);
            assert!(!there.path().join(name).exists(), "{name} was copied");
        }
        // Into the volume: the same.
        let object = open_for_change_at(to_dir.as_handle(), OsStr::new("back.txt")).unwrap();
        assert_eq!(
            rename_no_replace(
                &p,
                object.as_handle(),
                from_dir.as_handle(),
                OsStr::new("back.txt")
            ),
            Err(ERROR_NOT_SAME_DEVICE)
        );
        drop(object);
        assert!(!here.path().join("back.txt").exists());
        assert_eq!(fs::read(here.path().join("file.txt")).unwrap(), b"here");
        assert_eq!(
            fs::read(here.path().join("folder").join("sub").join("a")).unwrap(),
            b"a"
        );
        assert_eq!(fs::read(there.path().join("back.txt")).unwrap(), b"there");

        // Inside the second volume the rename works as on the first.
        let object = open_for_change_at(to_dir.as_handle(), OsStr::new("back.txt")).unwrap();
        rename_no_replace(
            &p,
            object.as_handle(),
            to_dir.as_handle(),
            OsStr::new("moved.txt"),
        )
        .unwrap();
        drop(object);
        assert_eq!(fs::read(there.path().join("moved.txt")).unwrap(), b"there");
        println!("the second-volume test ran");
    }
}
