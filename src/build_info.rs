#[derive(serde::Serialize)]
pub struct BuildInfo {
    pub version: &'static str,
    pub commit: &'static str,
    pub date: &'static str,
    pub target: &'static str,
}

pub const fn build_info() -> BuildInfo {
    BuildInfo {
        version: env!("CARGO_PKG_VERSION"),
        commit: env!("UNIFORK_BUILD_COMMIT"),
        date: env!("UNIFORK_BUILD_DATE"),
        target: env!("UNIFORK_BUILD_TARGET"),
    }
}
