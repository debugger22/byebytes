//! Moving and deleting folders.

use std::{fs, io, path::Path};

/// Create a folder that only this user can open.
pub fn create_private(path: &Path) -> io::Result<()> {
    let mut how = fs::DirBuilder::new();
    how.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut how, 0o700);
    how.create(path)
}

/// Move a folder in one step, or not at all. There must be nothing at the new place.
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "something is already there"));
    }
    if let Some(parent) = to.parent() {
        create_private(parent)?;
    }
    // On Windows a virus scanner or the search index may have a file open for a moment.
    let mut tries = if cfg!(windows) { 20 } else { 0 };
    loop {
        match fs::rename(from, to) {
            Err(e) if tries > 0 && e.kind() == io::ErrorKind::PermissionDenied => tries -= 1,
            other => return other,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Remove the numbered folder around something, once it is empty.
pub fn remove_empty_parent(place: &Path) {
    if let Some(parent) = place.parent() {
        // This fails when anything is left inside, which is what we want.
        let _ = fs::remove_dir(parent);
    }
}

/// Delete a folder and everything in it. Links are deleted, never followed.
pub fn remove_tree(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        // Some tools, such as Go, make their folders read-only.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            allow_changes(folder);
            fs::remove_dir_all(folder)
        }
        other => other,
    }
}

/// Let this user change every folder inside. Files are not touched, because one may be shared with
/// something outside through a second name.
fn allow_changes(folder: &Path) {
    let mut todo = vec![folder.to_owned()];
    while let Some(folder) = todo.pop() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o700));
        }
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        todo.extend(entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
    }
}

/// A file problem in words that follow "it".
pub fn explain(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::PermissionDenied if cfg!(windows) => "is open in another program, or you may not change it".into(),
        io::ErrorKind::PermissionDenied => "belongs to someone else, or you may not change it".into(),
        io::ErrorKind::CrossesDevices => "is on another disk".into(),
        io::ErrorKind::ResourceBusy => "is in use".into(),
        _ => format!("could not be changed: {e}"),
    }
}
