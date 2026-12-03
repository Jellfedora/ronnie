//! What the SSH host editors share (egui's and GPUI's): a PuTTY key's state, and the host checked
//! before it is saved or tested.

use std::path::Path;

use crate::ssh::{SshAuth, SshHost};
use crate::i18n::Strings;

/// A key file in the host editor: a PuTTY one (ssh can't read it) has an OpenSSH copy made by Ronnie.
pub enum PuttyKey {
    NotPutty,
    Ready { protected: bool },
    /// Protected by a passphrase not given yet (or `wrong`).
    Locked { wrong: bool },
    /// Can't be converted: the message, with {unsupported}, {damaged} or {write} for the texts.
    Failed(String),
}

impl PuttyKey {
    /// Makes the OpenSSH copy if needed (a protected key with `passphrase`).
    pub fn check(path: &Path, passphrase: Option<String>) -> Self {
        use crate::putty::Error;
        if !crate::ssh::is_putty_key(path) {
            return Self::NotPutty;
        }
        let protected = std::fs::read_to_string(crate::ssh::expand_home(path)).ok().and_then(|text| crate::putty::is_encrypted(&text)) == Some(true);
        match crate::ssh::putty_copy(path, || passphrase) {
            Ok(_) => Self::Ready { protected },
            Err(crate::ssh::PuttyCopyError::Key(Error::NeedsPassphrase)) => Self::Locked { wrong: false },
            Err(crate::ssh::PuttyCopyError::Key(Error::WrongPassphrase)) => Self::Locked { wrong: true },
            Err(crate::ssh::PuttyCopyError::Key(Error::Unsupported(kind))) => Self::Failed(format!("{{unsupported}} ({kind})")),
            Err(crate::ssh::PuttyCopyError::Key(Error::Format)) => Self::Failed("{damaged}".to_owned()),
            Err(crate::ssh::PuttyCopyError::Write(e)) => Self::Failed(format!("{{write}} : {e}")),
        }
    }
}

/// The host as typed, cleaned and checked: Err holds what is wrong.
pub fn checked_host(draft: &SshHost, port: &str, password_empty: bool, password_changed: bool, t: &'static Strings) -> Result<SshHost, &'static str> {
    let mut host = draft.clone();
    host.host = host.host.trim().to_owned();
    if host.host.is_empty() {
        return Err(t.host_required);
    }
    // ssh would read a value starting with "-" as an option.
    let dashed = |v: &Option<String>| v.as_deref().is_some_and(|v| v.trim_start().starts_with('-'));
    if host.host.starts_with('-') || dashed(&host.user) || dashed(&host.jump) {
        return Err(t.invalid_dash);
    }
    host.port = match port.trim() {
        "" => None,
        p => match p.parse::<u16>() {
            Ok(p) if p > 0 => Some(p),
            _ => return Err(t.invalid_port),
        },
    };
    host.start_dir = host.start_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned);
    host.name = host.name.trim().to_owned();
    if host.name.is_empty() {
        host.name = host.host.clone();
    }
    if host.identity_file.as_ref().is_some_and(|k| k.as_os_str().is_empty()) {
        host.identity_file = None;
    }
    let auth = host.auth_method();
    if auth == SshAuth::Key && host.identity_file.is_none() {
        return Err(t.key_required);
    }
    if auth != SshAuth::Key {
        host.identity_file = None;
    }
    if auth == SshAuth::Password && password_empty && (password_changed || !host.password_saved) {
        return Err(t.password_required);
    }
    Ok(host)
}

