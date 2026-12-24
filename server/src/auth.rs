//! Cloudflare Access: validation of the `Cf-Access-Jwt-Assertion` token.

use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;

const REFETCH_INTERVAL: Duration = Duration::from_secs(60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    #[serde(default)]
    kid: String,
    #[serde(default)]
    n: String,
    #[serde(default)]
    e: String,
}

pub struct Access {
    certs_url: String,
    issuer: String,
    audience: String,
    http: reqwest::Client,
    keys: RwLock<HashMap<String, DecodingKey>>,
    /// Time of the last fetch attempt; held while fetching.
    fetched: tokio::sync::Mutex<Option<Instant>>,
}

impl Access {
    pub fn new(team_domain: String, audience: String, http: reqwest::Client) -> Access {
        Access {
            certs_url: format!("https://{team_domain}/cdn-cgi/access/certs"),
            issuer: format!("https://{team_domain}"),
            audience,
            http,
            keys: RwLock::new(HashMap::new()),
            fetched: tokio::sync::Mutex::new(None),
        }
    }

    pub async fn verify(&self, token: &str) -> bool {
        let Ok(head) = decode_header(token) else {
            return false;
        };
        if head.alg != Algorithm::RS256 {
            return false;
        }
        let Some(kid) = head.kid else {
            return false;
        };
        match self.key(&kid).await {
            Some(key) => self.check(token, &key),
            None => false,
        }
    }

    fn check(&self, token: &str, key: &DecodingKey) -> bool {
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[&self.audience]);
        validation.set_issuer(&[&self.issuer]);
        validation.set_required_spec_claims(&["exp", "aud", "iss"]);
        validation.validate_exp = true;
        validation.validate_nbf = true;
        decode::<serde_json::Value>(token, key, &validation).is_ok()
    }

    fn cached(&self, kid: &str) -> Option<DecodingKey> {
        self.keys.read().unwrap_or_else(|e| e.into_inner()).get(kid).cloned()
    }

    async fn key(&self, kid: &str) -> Option<DecodingKey> {
        if let Some(key) = self.cached(kid) {
            return Some(key);
        }
        let mut fetched = self.fetched.lock().await;
        if let Some(key) = self.cached(kid) {
            return Some(key);
        }
        if fetched.is_some_and(|t| t.elapsed() < REFETCH_INTERVAL) {
            return None;
        }
        *fetched = Some(Instant::now());
        match self.fetch().await {
            Ok(keys) => *self.keys.write().unwrap_or_else(|e| e.into_inner()) = keys,
            Err(e) => eprintln!("popsearch-server: cannot fetch the Access certificates: {e}"),
        }
        self.cached(kid)
    }

    async fn fetch(&self) -> Result<HashMap<String, DecodingKey>, String> {
        let response = self
            .http
            .get(&self.certs_url)
            .timeout(FETCH_TIMEOUT)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?;
        let body = response.bytes().await.map_err(|e| e.to_string())?;
        let jwks: Jwks = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        Ok(jwks
            .keys
            .into_iter()
            .filter_map(|k| Some((k.kid, DecodingKey::from_rsa_components(&k.n, &k.e).ok()?)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::encoding::AsDer;
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use aws_lc_rs::signature::KeyPair as _;
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde_json::{Value, json};
    use std::time::{SystemTime, UNIX_EPOCH};

    const TEAM: &str = "team.example.com";
    const AUD: &str = "test-aud";

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    /// A key generated for this run, registered in the cache as `k1`.
    fn setup() -> (Access, EncodingKey) {
        let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = pair.as_der().unwrap();
        let pem = format!(
            "-----BEGIN {0}-----\n{1}\n-----END {0}-----\n",
            "PRIVATE KEY",
            STANDARD.encode(der.as_ref())
        );
        let public = pair.public_key();
        let n = URL_SAFE_NO_PAD.encode(public.modulus().big_endian_without_leading_zero());
        let e = URL_SAFE_NO_PAD.encode(public.exponent().big_endian_without_leading_zero());
        let access = Access::new(TEAM.to_string(), AUD.to_string(), reqwest::Client::new());
        access
            .keys
            .write()
            .unwrap()
            .insert("k1".to_string(), DecodingKey::from_rsa_components(&n, &e).unwrap());
        (access, EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap())
    }

    fn claims() -> Value {
        json!({ "aud": [AUD], "iss": format!("https://{TEAM}"), "exp": now() + 600, "nbf": now() - 10 })
    }

    fn with(name: &str, value: Value) -> Value {
        let mut c = claims();
        c[name] = value;
        c
    }

    fn sign(key: &EncodingKey, alg: Algorithm, claims: &Value) -> String {
        let mut header = Header::new(alg);
        header.kid = Some("k1".to_string());
        encode(&header, claims, key).unwrap()
    }

    #[tokio::test]
    async fn jwt_checks() {
        let (access, key) = setup();
        let rs256 = |c: &Value| sign(&key, Algorithm::RS256, c);
        assert!(access.verify(&rs256(&claims())).await);

        assert!(!access.verify("").await);
        assert!(!access.verify("a.b.c").await);
        assert!(!access.verify(&rs256(&with("aud", json!(["other"])))).await);
        assert!(!access.verify(&rs256(&with("iss", json!("https://evil.example.com")))).await);
        assert!(!access.verify(&rs256(&with("exp", json!(now() - 600)))).await);
        assert!(!access.verify(&rs256(&with("nbf", json!(now() + 600)))).await);
        let mut no_exp = claims();
        no_exp.as_object_mut().unwrap().remove("exp");
        assert!(!access.verify(&rs256(&no_exp)).await);

        assert!(!access.verify(&sign(&key, Algorithm::RS384, &claims())).await);
        let hmac = EncodingKey::from_secret(b"secret");
        assert!(!access.verify(&sign(&hmac, Algorithm::HS256, &claims())).await);

        // Signed by a different key.
        let (_, other) = setup();
        assert!(!access.verify(&sign(&other, Algorithm::RS256, &claims())).await);
    }
}
