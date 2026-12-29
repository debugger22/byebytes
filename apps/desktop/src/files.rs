//! Writing the full list of what is in a folder.

use std::{
    fs,
    io::{self, BufWriter, Write},
    path::Path,
};

pub fn save_list(folder: &Path, to: &Path) -> io::Result<()> {
    let mut out = BufWriter::new(fs::File::create(to)?);
    let mut todo = vec![folder.to_owned()];
    while let Some(next) = todo.pop() {
        let mut entries: Vec<_> = match fs::read_dir(&next) {
            Ok(entries) => entries.flatten().collect(),
            Err(e) => {
                writeln!(out, "{} (could not be read: {e})", next.display())?;
                continue;
            }
        };
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if entry.file_type()?.is_dir() {
                todo.push(entry.path());
            } else {
                writeln!(out, "{}", entry.path().display())?;
            }
        }
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_is_listed_once() {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join("a/b")).unwrap();
        for file in ["a/one", "a/b/two", "three"] {
            fs::write(temp.path().join(file), "").unwrap();
        }
        let to = temp.path().join("list.txt");
        save_list(&temp.path().join("a"), &to).unwrap();
        let text = fs::read_to_string(&to).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("two") && !text.contains("three"));
        assert!(save_list(&temp.path().join("a"), &temp.path().join("gone/list.txt")).is_err());
    }
}
