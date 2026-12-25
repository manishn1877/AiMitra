//! Stopping a started program together with everything it started.

/// Puts the child in its own process group (Unix). Windows uses `taskkill /T` instead.
pub fn own_group(cmd: &mut tokio::process::Command) {
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(not(unix))]
    let _ = cmd;
}

/// Kills the process and its descendants. Call this while the parent is still running.
/// A descendant that deliberately detaches itself can still survive.
pub fn kill_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(pid) {
        // SAFETY: killpg only sends a signal; the group was created by `own_group`.
        unsafe {
            libc::killpg(pid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .output();
    }
}

/// Cuts a long line without splitting a UTF-8 character (`String::truncate` would panic).
pub fn truncate_at_boundary(text: &mut String, max: usize) {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncating_never_splits_a_character() {
        let mut text = "ab€cd".to_string();
        truncate_at_boundary(&mut text, 3);
        assert_eq!(text, "ab");
        truncate_at_boundary(&mut text, 10);
        assert_eq!(text, "ab");
    }
}
