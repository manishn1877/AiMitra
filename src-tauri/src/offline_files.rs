//! File helpers for installing AiMitra's model and engine from a file or folder, for people
//! who have no internet connection (for example from a USB stick). Standard library only.

use std::fs;
use std::io::Read;
use std::path::Path;

/// Finds the registry file name that matches `file_name`, ignoring letter case.
/// Returns the registry's own spelling.
pub fn registry_match<'a>(file_name: &str, registry_names: &'a [String]) -> Option<&'a String> {
    registry_names
        .iter()
        .find(|name| name.eq_ignore_ascii_case(file_name))
}

/// True when the file starts with the zip signature `PK`.
pub fn has_zip_magic(path: &Path) -> bool {
    let mut magic = [0_u8; 2];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .map(|_| &magic == b"PK")
        .unwrap_or(false)
}

/// Copies a folder tree. Symbolic links are skipped, and the copy is refused if the folder holds
/// more than `max_files` files or `max_bytes` bytes (a safety net against picking the wrong
/// folder, such as a whole drive). Returns the number of files copied.
pub fn copy_dir_recursive(
    src: &Path,
    dst: &Path,
    max_files: usize,
    max_bytes: u64,
) -> Result<usize, String> {
    let mut files = 0_usize;
    let mut bytes = 0_u64;
    copy_inner(src, dst, max_files, max_bytes, &mut files, &mut bytes)?;
    Ok(files)
}

fn copy_inner(
    src: &Path,
    dst: &Path,
    max_files: usize,
    max_bytes: u64,
    files: &mut usize,
    bytes: &mut u64,
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("Could not create {}: {e}", dst.display()))?;
    let entries =
        fs::read_dir(src).map_err(|e| format!("Could not read {}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let Ok(meta) = fs::symlink_metadata(&from) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copy_inner(&from, &to, max_files, max_bytes, files, bytes)?;
        } else if meta.is_file() {
            *files += 1;
            *bytes += meta.len();
            if *files > max_files || *bytes > max_bytes {
                return Err(
                    "That folder is too large to be the engine. Choose the folder that contains llama-server.exe."
                        .to_string(),
                );
            }
            fs::copy(&from, &to).map_err(|e| format!("Could not copy {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static N: AtomicUsize = AtomicUsize::new(0);

    fn temp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "aimitra-off-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn registry_names_match_ignoring_case() {
        let names = vec![
            "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf".to_string(),
            "Phi-3-mini-4k-instruct-q4.gguf".to_string(),
        ];
        assert_eq!(
            registry_match("QWEN2.5-CODER-1.5B-INSTRUCT-Q4_K_M.GGUF", &names).map(String::as_str),
            Some("qwen2.5-coder-1.5b-instruct-q4_k_m.gguf")
        );
        assert!(registry_match("other-model.gguf", &names).is_none());
        assert!(registry_match("", &names).is_none());
    }

    #[test]
    fn zip_signature_is_detected() {
        let d = temp();
        fs::write(d.join("a.zip"), b"PK\x03\x04rest").unwrap();
        fs::write(d.join("b.zip"), b"not a zip").unwrap();
        fs::write(d.join("tiny"), b"P").unwrap();
        assert!(has_zip_magic(&d.join("a.zip")));
        assert!(!has_zip_magic(&d.join("b.zip")));
        assert!(!has_zip_magic(&d.join("tiny")));
        assert!(!has_zip_magic(&d.join("missing")));
    }

    #[test]
    fn folders_are_copied_with_their_structure() {
        let src = temp();
        let dst = temp().join("engine");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("llama-server.exe"), b"x").unwrap();
        fs::write(src.join("sub").join("ggml.dll"), b"yy").unwrap();
        assert_eq!(copy_dir_recursive(&src, &dst, 100, 1_000_000).unwrap(), 2);
        assert_eq!(fs::read(dst.join("sub").join("ggml.dll")).unwrap(), b"yy");
    }

    #[test]
    fn oversized_folders_are_refused() {
        let src = temp();
        for i in 0..5 {
            fs::write(src.join(format!("f{i}")), b"data").unwrap();
        }
        assert!(copy_dir_recursive(&src, &temp().join("o1"), 3, 1_000_000).is_err());
        assert!(copy_dir_recursive(&src, &temp().join("o2"), 100, 10).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let src = temp();
        let outside = temp();
        fs::write(outside.join("secret.txt"), b"s").unwrap();
        std::os::unix::fs::symlink(&outside, src.join("link")).unwrap();
        fs::write(src.join("real.txt"), b"r").unwrap();
        let dst = temp().join("out");
        assert_eq!(copy_dir_recursive(&src, &dst, 100, 1_000_000).unwrap(), 1);
        assert!(!dst.join("link").exists());
    }
}
