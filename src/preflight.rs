#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Passed,
    Unverified,
    Warning,
    Failed,
}

impl Status {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Unverified => "unverified",
            Self::Warning => "warning",
            Self::Failed => "failed",
        }
    }
}
