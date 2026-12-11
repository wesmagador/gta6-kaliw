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

    pub fn status(&self) -> String {
        match &self.check {
            Check::Checking => "Checking for updates…".to_owned(),
            Check::Failed(why) => format!("Could not check for updates. {why}"),
            Check::Idle | Check::Available(_) => String::new(),
        }
    }
}
