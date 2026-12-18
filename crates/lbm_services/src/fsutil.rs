//! Small filesystem helpers.

use std::{fs, io, path::Path};

/// Write through a temp file and rename, so readers never see a partial file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_leaves_no_tmp() {
        let d = std::env::temp_dir().join(format!("lbm_fs_{}", std::process::id()));
        let p = d.join("sub/a.txt");
        atomic_write(&p, b"hi").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"hi");
        assert!(!d.join("sub/a.txt.tmp").exists());
        atomic_write(&p, b"yo").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"yo");
        fs::remove_dir_all(d).unwrap();
    }
}
