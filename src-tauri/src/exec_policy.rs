//! Rules for what AiMitra hands to programs it starts on the user's behalf.
//!
//! This is NOT a sandbox. Code started from AiMitra still runs with the user's own permissions.
//! What this module does is reduce accidental damage: secrets in environment variables are not
//! passed on to generated code, dev servers or terminals.

/// Name fragments that mark an environment variable as secret.
const SECRET_FRAGMENTS: &[&str] = &[
    "KEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "PRIVATE",
    "AUTH",
    "COOKIE",
    "SESSION",
];

/// Prefixes of well-known provider variables that are secret or account-bound.
const SECRET_PREFIXES: &[&str] = &[
    "AWS_",
    "AZURE_",
    "GOOGLE_APPLICATION",
    "GCP_",
    "GITHUB_",
    "GH_",
    "GITLAB_",
    "NPM_CONFIG_",
    "ANTHROPIC",
    "OPENAI",
    "HF_",
    "HUGGING",
    "SSH_",
    "DOCKER_",
    "KUBE",
    "CLAUDE",
];

/// Variables that contain a secret-looking word but are needed or harmless.
const KEEP: &[&str] = &[
    "KEYBOARD_LAYOUT",
    "SESSIONNAME",
    "XDG_SESSION_TYPE",
    "XDG_SESSION_ID",
    "XDG_SESSION_CLASS",
    "XDG_SESSION_DESKTOP",
];

pub fn is_sensitive_env(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if KEEP.contains(&upper.as_str()) {
        return false;
    }
    SECRET_PREFIXES.iter().any(|p| upper.starts_with(p))
        || SECRET_FRAGMENTS.iter().any(|f| upper.contains(f))
}

/// The names (from `names`) that must not be passed to child programs.
pub fn names_to_strip<I>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    names.into_iter().filter(|n| is_sensitive_env(n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_recognised() {
        for name in [
            "GITHUB_TOKEN",
            "gh_token",
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "HF_TOKEN",
            "MY_DB_PASSWORD",
            "SSH_AUTH_SOCK",
            "NPM_CONFIG__AUTH",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "STRIPE_SECRET",
        ] {
            assert!(is_sensitive_env(name), "{name} should be stripped");
        }
    }

    #[test]
    fn ordinary_variables_are_kept() {
        for name in [
            "PATH",
            "PATHEXT",
            "SystemRoot",
            "TEMP",
            "TMP",
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LANG",
            "COMSPEC",
            "SESSIONNAME",
            "XDG_SESSION_TYPE",
            "PYTHONPATH",
            "NODE_ENV",
        ] {
            assert!(!is_sensitive_env(name), "{name} should be kept");
        }
    }

    #[test]
    fn strip_list_is_filtered_from_a_mixed_environment() {
        let stripped = names_to_strip(
            ["PATH", "GITHUB_TOKEN", "TEMP", "AWS_REGION"]
                .iter()
                .map(|s| s.to_string()),
        );
        assert_eq!(stripped, vec!["GITHUB_TOKEN", "AWS_REGION"]);
    }
}
