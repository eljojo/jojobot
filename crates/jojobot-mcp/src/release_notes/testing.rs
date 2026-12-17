//! Test-only items moved out of the product file; compiled only where the file's gate is on.

/// **Whether a folder name is one a release files its notes under**: `deploy-`
/// and the release's number as its tag writes it, `9` or `9.2.4`, never an empty
/// part. Only the case over the notes directory asks.
pub(crate) fn is_a_deploy_folder(name: &str) -> bool {
    name.strip_prefix("deploy-").is_some_and(|number| {
        number
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
    })
}
