use std::net::SocketAddr;
use std::path::PathBuf;

pub const HELP: &str = "\
Metal TV gallery: a small self-hosted clip gallery.

Settings are environment variables:
  METAL_GALLERY_TOKEN          Upload token, 16+ characters. Required.
  METAL_GALLERY_VIEW_PASSWORD  Password that lets friends see the clip list, 10+ characters.
  METAL_GALLERY_PUBLIC_INDEX   Set to 1 to show the clip list to everyone.
  METAL_GALLERY_PUBLIC_URL     Address people open, such as https://clips.example.com.
  METAL_GALLERY_LISTEN         Address to listen on. Default 127.0.0.1:8480.
  METAL_GALLERY_DATA           Folder for clips. Default ./data.
  METAL_GALLERY_MAX_FILE_MB    Largest clip. Default 512.
  METAL_GALLERY_MAX_TOTAL_MB   Space for all clips. Default 20480 (20 GB).
";

pub struct Config {
    pub token: String,
    pub view_password: Option<String>,
    pub public_index: bool,
    pub public_url: String,
    pub listen: SocketAddr,
    pub data: PathBuf,
    pub max_file: u64,
    pub max_total: u64,
}

impl Config {
    /// `get` looks up a setting by its name without the `METAL_GALLERY_` prefix.
    /// Error messages never include secret values.
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let get = |name: &str| get(name).filter(|v| !v.is_empty());
        let token = get("TOKEN").ok_or_else(|| {
            format!(
                "METAL_GALLERY_TOKEN is not set. Here is a new random one you can use:\n  {}",
                crate::store::random_hex::<32>()
            )
        })?;
        if token.len() < 16 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("METAL_GALLERY_TOKEN needs 16 or more letters, digits or symbols, without spaces.".into());
        }
        let view_password = get("VIEW_PASSWORD");
        if view_password.as_ref().is_some_and(|p| p.chars().count() < 10) {
            return Err("METAL_GALLERY_VIEW_PASSWORD needs 10 or more characters.".into());
        }
        let public_index = match get("PUBLIC_INDEX").as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            Some(_) => return Err("METAL_GALLERY_PUBLIC_INDEX must be 0 or 1.".into()),
        };
        let listen: SocketAddr = get("LISTEN")
            .unwrap_or_else(|| "127.0.0.1:8480".into())
            .parse()
            .map_err(|_| "METAL_GALLERY_LISTEN must look like 127.0.0.1:8480.")?;
        let public_url = get("PUBLIC_URL").unwrap_or_else(|| format!("http://{listen}"));
        let public_url = public_url.trim_end_matches('/').to_string();
        let valid = public_url.parse::<axum::http::Uri>().is_ok_and(|u| {
            matches!(u.scheme_str(), Some("http" | "https")) && u.path() == "/" && u.query().is_none()
        });
        if !valid {
            return Err("METAL_GALLERY_PUBLIC_URL must look like https://clips.example.com, without a path.".into());
        }
        let megabytes = |name: &str, default: u64| match get(name) {
            None => Ok(default * 1_048_576),
            Some(v) => v
                .parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
                .and_then(|n| n.checked_mul(1_048_576))
                .ok_or_else(|| format!("METAL_GALLERY_{name} must be a whole number of megabytes.")),
        };
        Ok(Self {
            token,
            view_password,
            public_index,
            public_url,
            listen,
            data: get("DATA").unwrap_or_else(|| "data".into()).into(),
            max_file: megabytes("MAX_FILE_MB", 512)?,
            max_total: megabytes("MAX_TOTAL_MB", 20_480)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(vars: &[(&str, &str)]) -> Result<Config, String> {
        Config::load(|name| vars.iter().find(|v| v.0 == name).map(|v| v.1.to_string()))
    }

    #[test]
    fn needs_a_token_and_starts_private_on_localhost() {
        assert!(load(&[]).is_err());
        assert!(load(&[("TOKEN", "short")]).is_err());
        let token = ("TOKEN", "0123456789abcdef");
        let cfg = load(&[token]).ok().unwrap();
        assert!(cfg.listen.ip().is_loopback() && !cfg.public_index);
        assert_eq!(cfg.public_url, "http://127.0.0.1:8480");
        let cfg = load(&[token, ("PUBLIC_URL", "https://clips.example.com/")]).ok().unwrap();
        assert_eq!(cfg.public_url, "https://clips.example.com");
        for bad in ["clips.example.com", "ftp://a", "https://a/b", "https://a?b", "https://a\"b"] {
            assert!(load(&[token, ("PUBLIC_URL", bad)]).is_err(), "{bad}");
        }
        assert!(load(&[token, ("MAX_FILE_MB", "lots")]).is_err());
        assert!(load(&[token, ("PUBLIC_INDEX", "no")]).is_err());
    }
}
