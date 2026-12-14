//! How UniFork trusts the controller's certificate: the system roots plus an
//! optional CA bundle, or the SHA-256 fingerprint of the exact leaf. Most
//! gateways present a self-signed certificate, so a failed check names the
//! fingerprint the controller presented.

use std::{
    fmt,
    sync::{Arc, OnceLock},
};

use rustls::{
    ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{
        CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
    },
    pki_types::{CertificateDer, ServerName, UnixTime, pem::PemObject},
};

const FINGERPRINT_VARIABLE: &str = "UNIFORK_CONTROLLER_FINGERPRINT";

/// SHA-256 of a DER certificate, written as colon-separated hex pairs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    pub fn of(certificate: &[u8]) -> Self {
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, certificate);
        let mut bytes = [0; 32];
        bytes.copy_from_slice(digest.as_ref());
        Fingerprint(bytes)
    }

    /// Accepts the forms browsers and `openssl x509 -fingerprint` print:
    /// an optional `sha256:` prefix and pairs separated by colons or nothing.
    pub fn parse(text: &str) -> Result<Self, super::Error> {
        let text = text.trim();
        let text = match text.get(..7) {
            Some(prefix) if prefix.eq_ignore_ascii_case("sha256:") => &text[7..],
            _ => text,
        };
        let digits: Vec<u8> = text.bytes().filter(|byte| *byte != b':').collect();
        let invalid = || format!("{FINGERPRINT_VARIABLE} must be a SHA-256 fingerprint");
        if digits.len() != 64 {
            return Err(invalid().into());
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(digits.chunks(2)) {
            let pair = std::str::from_utf8(pair).map_err(|_| invalid())?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| invalid())?;
        }
        Ok(Fingerprint(bytes))
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(":")?;
            }
            write!(f, "{byte:02X}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Debug)]
struct Verifier {
    /// `None` when there is nothing to chain to, as in an image without roots.
    chain: Option<Arc<WebPkiServerVerifier>>,
    pinned: Option<Fingerprint>,
    observed: Option<Arc<OnceLock<Fingerprint>>>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let presented = Fingerprint::of(end_entity);
        if let Some(pinned) = self.pinned {
            return if presented == pinned {
                Ok(ServerCertVerified::assertion())
            } else {
                Err(Error::General(format!(
                    "controller certificate fingerprint is {presented}, \
                     but {FINGERPRINT_VARIABLE} expects {pinned}"
                )))
            };
        }
        let reason = match &self.chain {
            Some(chain) => match chain.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ) {
                Ok(verified) => return Ok(verified),
                Err(error) => error.to_string(),
            },
            None => "no trusted roots".to_owned(),
        };
        if let Some(observed) = &self.observed {
            let _ = observed.set(presented);
        }
        Err(Error::General(format!(
            "controller certificate is not trusted ({reason}); if this is your \
             controller, set {FINGERPRINT_VARIABLE}={presented}"
        )))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, signature, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, signature, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// The client TLS settings for the controller. A pinned fingerprint replaces
/// chain validation; otherwise the system roots and `ca` must vouch for it.
pub(super) fn client_config(
    ca: Option<&[u8]>,
    pinned: Option<Fingerprint>,
) -> Result<ClientConfig, super::Error> {
    configure(ca, pinned, None)
}

pub(super) fn probe_config(
    ca: Option<&[u8]>,
    observed: Arc<OnceLock<Fingerprint>>,
) -> Result<ClientConfig, super::Error> {
    configure(ca, None, Some(observed))
}

fn configure(
    ca: Option<&[u8]>,
    pinned: Option<Fingerprint>,
    observed: Option<Arc<OnceLock<Fingerprint>>>,
) -> Result<ClientConfig, super::Error> {
    if ca.is_some() && pinned.is_some() {
        return Err(
            format!("set either UNIFORK_CONTROLLER_CA_FILE or {FINGERPRINT_VARIABLE}").into(),
        );
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let chain = match pinned {
        Some(_) => None,
        None => chain_verifier(ca, &provider)?,
    };
    let verifier = Verifier {
        chain,
        pinned,
        observed,
        algorithms: provider.signature_verification_algorithms,
    };
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth())
}

fn chain_verifier(
    ca: Option<&[u8]>,
    provider: &Arc<CryptoProvider>,
) -> Result<Option<Arc<WebPkiServerVerifier>>, super::Error> {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if let Some(ca) = ca {
        let extra = CertificateDer::pem_slice_iter(ca).collect::<Result<Vec<_>, _>>()?;
        if extra.is_empty() {
            return Err("UNIFORK_CONTROLLER_CA_FILE contains no certificates".into());
        }
        for certificate in extra {
            roots.add(certificate)?;
        }
    }
    if roots.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DER: &[u8] = b"not a real certificate, only bytes to hash";

    #[test]
    fn fingerprint_round_trips_through_the_printed_forms() {
        let fingerprint = Fingerprint::of(DER);
        let printed = fingerprint.to_string();
        assert_eq!(printed.len(), 32 * 3 - 1);
        assert_eq!(Fingerprint::parse(&printed).unwrap(), fingerprint);
        assert_eq!(
            Fingerprint::parse(&format!("SHA256:{printed}")).unwrap(),
            fingerprint
        );
        let bare = printed.replace(':', "").to_lowercase();
        assert_eq!(
            Fingerprint::parse(&format!(" sha256:{bare} ")).unwrap(),
            fingerprint
        );
    }

    #[test]
    fn fingerprint_rejects_other_lengths_and_digits() {
        let printed = Fingerprint::of(DER).to_string();
        for bad in ["", "sha1:AB", &printed[3..], &printed.replace('A', "G")] {
            assert!(Fingerprint::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ca_and_fingerprint_are_exclusive() {
        let pinned = Some(Fingerprint::of(DER));
        assert!(client_config(Some(b"pem"), pinned).is_err());
        assert!(client_config(None, pinned).is_ok());
    }

    #[test]
    fn untrusted_certificate_names_its_fingerprint() {
        let verifier = Verifier {
            chain: None,
            pinned: None,
            observed: None,
            algorithms: rustls::crypto::aws_lc_rs::default_provider()
                .signature_verification_algorithms,
        };
        let name = ServerName::try_from("192.0.2.1").unwrap();
        let error = verifier
            .verify_server_cert(&CertificateDer::from(DER), &[], &name, &[], UnixTime::now())
            .unwrap_err()
            .to_string();
        assert!(error.contains(&format!(
            "UNIFORK_CONTROLLER_FINGERPRINT={}",
            Fingerprint::of(DER)
        )));
    }

    #[test]
    fn pinned_fingerprint_accepts_only_that_leaf() {
        let verifier = Verifier {
            chain: None,
            pinned: Some(Fingerprint::of(DER)),
            observed: None,
            algorithms: rustls::crypto::aws_lc_rs::default_provider()
                .signature_verification_algorithms,
        };
        let name = ServerName::try_from("192.0.2.1").unwrap();
        let check = |der: &'static [u8]| {
            verifier.verify_server_cert(
                &CertificateDer::from(der),
                &[],
                &name,
                &[],
                UnixTime::now(),
            )
        };
        assert!(check(DER).is_ok());
        assert!(check(b"another leaf").is_err());
    }
}
