#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Idle,
    Checking,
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

    pub fn status(&self) -> &str {
        match &self.check {
            Check::Checking => "Checking for updates…",
            Check::Failed(why) => why,
            Check::Idle | Check::Available(_) => "",
        }
    }
}
