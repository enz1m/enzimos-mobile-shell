//! TLS to a computer: its self-signed certificate is pinned by SHA-256 (as the desktop's Android
//! companion does). While pairing, the certificate is taken as presented and its fingerprint goes
//! into the six-digit code both sides show, so a stranger's certificate gives a different code.

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, SignatureScheme};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub struct Pinned {
    /// Lowercase hex SHA-256 the certificate must have ("" while pairing: any, recorded)
    want: String,
    /// What the computer presented
    pub seen: Mutex<String>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let fp = crate::hex(&Sha256::digest(end_entity.as_ref()));
        if let Ok(mut s) = self.seen.lock() {
            *s = fp.clone();
        }
        if !self.want.is_empty() && !self.want.eq_ignore_ascii_case(&fp) {
            return Err(Error::General("the computer's certificate changed".into()));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// A connector that accepts only the certificate `want` (any, recorded, when empty)
// (ring: no C toolchain beyond the cross compiler; post-quantum key exchange isn't needed here)
#[allow(deprecated)]
pub fn connector(want: &str) -> Result<(tokio_rustls::TlsConnector, Arc<Pinned>), String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let pinned = Arc::new(Pinned { want: want.to_ascii_lowercase(), seen: Mutex::new(String::new()), provider: provider.clone() });
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(pinned.clone())
        .with_no_client_auth();
    Ok((tokio_rustls::TlsConnector::from(Arc::new(config)), pinned))
}

/// The six digits both sides show while pairing (the desktop's `pairing_code`)
pub fn pairing_code(fp: &str, client_nonce: &str, host_nonce: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"enzremote-pair-v1\n");
    h.update(fp.to_ascii_lowercase().as_bytes());
    h.update(b"\n");
    h.update(client_nonce.as_bytes());
    h.update(b"\n");
    h.update(host_nonce.as_bytes());
    let d = h.finalize();
    format!("{:06}", u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000)
}

#[cfg(test)]
mod tests {
    #[test]
    fn code_is_six_digits() {
        let c = super::pairing_code("AB", "00", "11");
        assert_eq!(c.len(), 6);
        assert_eq!(c, super::pairing_code("ab", "00", "11"));
    }
}
