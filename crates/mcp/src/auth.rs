use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

pub(crate) fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

pub fn generate_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
        };
        // The system-preferred RNG takes a null algorithm handle and fills exactly this buffer.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status < 0 {
            return Err(io::Error::other(format!(
                "BCryptGenRandom failed ({status:#x})"
            )));
        }
    }
    #[cfg(unix)]
    {
        use std::io::Read;
        fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    }
    #[cfg(not(any(unix, windows)))]
    return Err(io::Error::new(io::ErrorKind::Unsupported, "no system RNG"));
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn validate(token: &str) -> io::Result<()> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(invalid("token must contain visible ASCII without spaces"));
    }
    Ok(())
}

pub(crate) fn matches_token(expected: &[u8], supplied: &[u8]) -> bool {
    let mut diff = expected.len() ^ supplied.len();
    for (i, &byte) in expected.iter().enumerate() {
        diff |= usize::from(std::hint::black_box(
            byte ^ supplied.get(i).copied().unwrap_or(0),
        ));
    }
    diff == 0
}

#[derive(Default)]
pub struct Credentials {
    pub token: Option<String>,
    pub variable: Option<String>,
    pub file: Option<PathBuf>,
}
impl Credentials {
    pub fn resolve(&self, proxy: bool) -> io::Result<String> {
        self.resolve_with_source(proxy).map(|(token, _)| token)
    }

    /// Returns the token and whether it was generated for this listener.
    pub fn resolve_with_source(&self, proxy: bool) -> io::Result<(String, bool)> {
        let token = if let Some(token) = &self.token {
            token.clone()
        } else if let Some(var) = &self.variable {
            env::var(var).map_err(|err| {
                let reason = match err {
                    env::VarError::NotPresent => "is not set",
                    env::VarError::NotUnicode(_) => "is not valid Unicode",
                };
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("environment variable {var} {reason}"),
                )
            })?
        } else if proxy {
            if let Some(path) = &self.file {
                fs::read_to_string(path)?.trim().to_owned()
            } else {
                env::var("ARKNIGHTS_MCP_TOKEN")
                    .map_err(|_| invalid("proxy requires a bearer token"))?
            }
        } else {
            return Ok((generate_token()?, true));
        };
        validate(&token)?;
        Ok((token, false))
    }

    pub fn publish(&self, token: &str) -> io::Result<()> {
        if let Some(path) = &self.file {
            let temp = path.with_file_name(format!(".arknights-{}.tmp", generate_token()?));
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temp)?;
            let written = writeln!(file, "{token}").and_then(|_| file.sync_all());
            drop(file);
            if let Err(e) = written.and_then(|_| fs::rename(&temp, path)) {
                let _ = fs::remove_file(temp);
                return Err(e);
            }
        }
        Ok(())
    }
}
