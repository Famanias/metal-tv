//! AWS Signature Version 4, as far as S3-compatible storage needs it: signed headers for the
//! upload, and a signed link for reading it back. Hashing is done by Windows (BCrypt).

use chrono::{DateTime, Utc};
use windows::Win32::Security::Cryptography::{
    BCryptHash, BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE,
};

/// Says the body isn't covered by the signature. TLS already protects it, and hashing first would
/// mean reading the whole file twice.
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    assert!(status.is_ok(), "SHA-256 is part of Windows");
    out
}

fn hmac(key: &[u8], data: &str) -> [u8; 32] {
    let mut out = [0; 32];
    let algorithm = BCRYPT_HMAC_SHA256_ALG_HANDLE;
    let status = unsafe { BCryptHash(algorithm, Some(key), data.as_bytes(), &mut out) };
    assert!(status.is_ok(), "HMAC-SHA-256 is part of Windows");
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Percent-encodes everything but letters, digits and `-._~`, plus `/` if `keep_slash`.
pub fn percent_encode(text: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || (keep_slash && b == b'/') {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

pub struct Signer<'a> {
    pub access_key_id: &'a str,
    pub secret_key: &'a str,
    pub region: &'a str,
    pub at: DateTime<Utc>,
}

impl Signer<'_> {
    pub fn timestamp(&self) -> String {
        self.at.format("%Y%m%dT%H%M%SZ").to_string()
    }

    fn scope(&self) -> String {
        format!("{}/{}/s3/aws4_request", self.at.format("%Y%m%d"), self.region)
    }

    fn signature(
        &self,
        method: &str,
        path: &str,
        query: &str,
        headers: &[(&str, String)],
        signed: &str,
        payload_hash: &str,
    ) -> String {
        let headers: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
        let request = format!("{method}\n{path}\n{query}\n{headers}\n{signed}\n{payload_hash}");
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            self.timestamp(),
            self.scope(),
            hex(&sha256(request.as_bytes()))
        );
        let key = format!("AWS4{}", self.secret_key);
        let day = self.at.format("%Y%m%d").to_string();
        let key = [day.as_str(), self.region, "s3", "aws4_request"]
            .iter()
            .fold(key.into_bytes(), |key, part| hmac(&key, part).to_vec());
        hex(&hmac(&key, &to_sign))
    }

    /// The `Authorization` header. `path` is already percent-encoded; `headers` have lower-case
    /// names in alphabetical order and include `host`.
    pub fn authorization(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, String)],
        payload_hash: &str,
    ) -> String {
        let signed: Vec<&str> = headers.iter().map(|(k, _)| *k).collect();
        let signed = signed.join(";");
        let signature = self.signature(method, path, "", headers, &signed, payload_hash);
        format!(
            "AWS4-HMAC-SHA256 Credential={}/{},SignedHeaders={signed},Signature={signature}",
            self.access_key_id,
            self.scope()
        )
    }

    /// The query string that lets anyone GET `path` for `expires_secs`.
    pub fn presigned_query(&self, host: &str, path: &str, expires_secs: u32) -> String {
        let credential = format!("{}/{}", self.access_key_id, self.scope());
        let query = format!(
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential={}&X-Amz-Date={}&X-Amz-Expires={expires_secs}&X-Amz-SignedHeaders=host",
            percent_encode(&credential, false),
            self.timestamp()
        );
        let headers = [("host", host.to_owned())];
        let signature = self.signature("GET", path, &query, &headers, "host", UNSIGNED_PAYLOAD);
        format!("{query}&X-Amz-Signature={signature}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// The worked examples in "Authenticating Requests (AWS Signature Version 4)" in the Amazon S3
    /// API reference, with the credentials published there.
    fn example() -> Signer<'static> {
        Signer {
            access_key_id: "AKIAIOSFODNN7EXAMPLE",
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
            at: Utc.with_ymd_and_hms(2013, 5, 24, 0, 0, 0).unwrap(),
        }
    }
    const HOST: &str = "examplebucket.s3.amazonaws.com";
    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    #[test]
    fn matches_the_aws_get_object_example() {
        let headers = [
            ("host", HOST.into()),
            ("range", "bytes=0-9".into()),
            ("x-amz-content-sha256", EMPTY.into()),
            ("x-amz-date", example().timestamp()),
        ];
        assert_eq!(hex(&sha256(b"")), EMPTY);
        assert_eq!(
            example().authorization("GET", "/test.txt", &headers, EMPTY),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,\
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn matches_the_aws_put_object_example() {
        let hash = hex(&sha256(b"Welcome to Amazon S3."));
        let headers = [
            ("date", "Fri, 24 May 2013 00:00:00 GMT".into()),
            ("host", HOST.into()),
            ("x-amz-content-sha256", hash.clone()),
            ("x-amz-date", example().timestamp()),
            ("x-amz-storage-class", "REDUCED_REDUNDANCY".into()),
        ];
        let path = percent_encode("/test$file.text", true);
        assert_eq!(path, "/test%24file.text");
        let header = example().authorization("PUT", &path, &headers, &hash);
        assert!(header.ends_with("98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"));
    }

    #[test]
    fn matches_the_aws_presigned_url_example() {
        assert_eq!(
            example().presigned_query(HOST, "/test.txt", 86400),
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }
}
