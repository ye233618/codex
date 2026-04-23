use super::ContextualUserFragment;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UserInstructions {
    pub(crate) directory: String,
    pub(crate) text: Option<String>,
}

impl ContextualUserFragment for UserInstructions {
    const ROLE: &'static str = "user";
    const START_MARKER: &'static str = "# AGENTS.md instructions for ";
    const END_MARKER: &'static str = "</INSTRUCTIONS>";

    fn body(&self) -> String {
        match self
            .text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            Some(text) => format!("{}\n\n<INSTRUCTIONS>\n{text}\n", self.directory),
            None => format!(
                "{}\n\n<INSTRUCTIONS>\nNo AGENTS.md instructions are currently active for this directory.\n",
                self.directory
            ),
        }
    }
}
