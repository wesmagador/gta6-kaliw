#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Idle,
    Checking,
    Current,
    Available(String),
    Failed(String),
}

pub struct Notices {
    pub enabled: bool,
    pub check: Check,
}

impl Notices {
    pub fn offer(&self) -> &str {
        match &self.check {
            Check::Available(commit) => commit,
            _ => "",
        }
    }
}
