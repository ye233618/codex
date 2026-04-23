use super::ContextualUserFragment;
use codex_protocol::protocol::DEVELOPER_INSTRUCTIONS_CLOSE_TAG;
use codex_protocol::protocol::DEVELOPER_INSTRUCTIONS_OPEN_TAG;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DeveloperInstructions {
    pub(crate) text: Option<String>,
}

impl ContextualUserFragment for DeveloperInstructions {
    const ROLE: &'static str = "developer";
    const START_MARKER: &'static str = DEVELOPER_INSTRUCTIONS_OPEN_TAG;
    const END_MARKER: &'static str = DEVELOPER_INSTRUCTIONS_CLOSE_TAG;

    fn body(&self) -> String {
        match self
            .text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            Some(text) => format!("\n{text}\n"),
            None => "\nNo additional developer instructions are currently active.\n".to_string(),
        }
    }
}
