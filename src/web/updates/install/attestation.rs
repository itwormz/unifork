use serde_json::{Value, json};
use sigstore_verify::{
    Error, IdentityMatcher, VerificationPolicy, Verifier,
    trust_root::{SIGSTORE_PRODUCTION_TRUSTED_ROOT, TrustedRoot},
    types::{Bundle, Sha256Hash, SignatureContent},
};

const ISSUER: &str = "https://token.actions.githubusercontent.com";
const WORKFLOW: &str = ".github/workflows/release.yml";

pub(super) fn verified(raw: &[u8], digest: &str, name: &str, repository: &str, tag: &str) -> bool {
    let reference = format!("refs/tags/{tag}");
    let identity = format!("{repository}/{WORKFLOW}@{reference}");
    let Ok((bundle, result)) = verify(raw, digest, identity) else {
        return false;
    };
    let Some(certificate) = result.certificate() else {
        return false;
    };
    let claims = &certificate.ci_claims;
    let Some(commit) = claims.source_repository_digest.as_deref() else {
        return false;
    };
    if claims.source_repository_uri.as_deref() != Some(repository)
        || claims.source_repository_ref.as_deref() != Some(&reference)
        || claims.runner_environment.as_deref() != Some("github-hosted")
        || claims.build_trigger.as_deref() != Some("push")
    {
        return false;
    }
    let SignatureContent::DsseEnvelope(envelope) = bundle.content else {
        return false;
    };
    if envelope.payload_type != "application/vnd.in-toto+json" {
        return false;
    }
    let Ok(statement) = serde_json::from_slice::<Value>(envelope.payload.as_bytes()) else {
        return false;
    };
    let definition = &statement["predicate"]["buildDefinition"];
    statement["_type"] == "https://in-toto.io/Statement/v1"
        && statement["predicateType"] == "https://slsa.dev/provenance/v1"
        && exactly_one(&statement["subject"], "name", name)
            .is_some_and(|subject| subject["digest"] == json!({"sha256": digest}))
        && definition["buildType"] == "https://actions.github.io/buildtypes/workflow/v1"
        && definition["externalParameters"]["workflow"]
            == json!({"repository": repository, "path": WORKFLOW, "ref": reference})
        && definition["internalParameters"]["github"]["event_name"] == "push"
        && definition["internalParameters"]["github"]["runner_environment"] == "github-hosted"
        && exactly_one(
            &definition["resolvedDependencies"],
            "uri",
            &format!("git+{repository}@{reference}"),
        )
        .is_some_and(|source| source["digest"]["gitCommit"] == commit)
}

fn exactly_one<'a>(list: &'a Value, key: &str, value: &str) -> Option<&'a Value> {
    let mut matching = list.as_array()?.iter().filter(|item| item[key] == value);
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

fn verify(
    raw: &[u8],
    digest: &str,
    identity: String,
) -> Result<(Bundle, sigstore_verify::VerificationResult), Error> {
    let json = std::str::from_utf8(raw).map_err(|error| Error::InvalidBundle(error.to_string()))?;
    let bundle = Bundle::from_json(json)?;
    let root = TrustedRoot::from_json(SIGSTORE_PRODUCTION_TRUSTED_ROOT)?;
    let policy = VerificationPolicy::new(IdentityMatcher::Uri(identity), ISSUER);
    let result = Verifier::new(&root)?.verify(Sha256Hash::from_hex(digest)?, &bundle, &policy)?;
    Ok((bundle, result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_bundle_verifies_for_its_signer_and_is_rejected_for_unifork() {
        // Published SantaCita v0.3.7 bundle, from its repository's offline contract fixtures.
        let bundle = include_bytes!("../../../../tests/fixtures/public-ceh-0.3.7.sigstore.json");
        let digest = "46ec5571f9b946ab6a059d322592266b5ef29b674f6cdf82ae771abe6979aa0d";
        let signer = "https://github.com/itwormz/extranjeria-cita-helper/.github/workflows/build.yml@refs/tags/v0.3.7";
        assert!(verify(bundle, digest, signer.into()).is_ok());
        let repository = "https://github.com/itwormz/unifork";
        let unifork = format!("{repository}/{WORKFLOW}@refs/tags/v0.3.7");
        assert!(matches!(
            verify(bundle, digest, unifork),
            Err(Error::IdentityMismatch { .. })
        ));
        assert!(!verified(
            bundle,
            digest,
            "unifork-0.3.7-linux-aarch64.tar.gz",
            repository,
            "v0.3.7"
        ));
        assert!(!verified(
            b"{}",
            digest,
            "unifork-0.3.7-linux-aarch64.tar.gz",
            repository,
            "v0.3.7"
        ));
    }
}
