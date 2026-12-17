//! The pipeline replay models: a push, with its pipeline values.

use super::*;

/// The pipeline replay models: a push to `branch`, every parameter at its default.
pub(super) struct Push {
    pub branch: String,
    pub parameters: BTreeMap<String, String>,
}

impl Push {
    /// The value of `pipeline.<...>` on this push, if replay knows it.
    pub(super) fn value(&self, expression: &str) -> Option<String> {
        match expression {
            "pipeline.git.branch" => Some(self.branch.clone()),
            "pipeline.git.tag" => Some(String::new()),
            "pipeline.trigger_source" | "pipeline.trigger.type" => Some("webhook".to_string()),
            _ => expression
                .strip_prefix("pipeline.parameters.")
                .and_then(|name| self.parameters.get(name).cloned()),
        }
    }

    /// `text` with each `<< pipeline.x >>` filled in.
    pub(super) fn substitute(&self, text: &str) -> Result<String, String> {
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("<<") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let end = after
                .find(">>")
                .ok_or_else(|| format!("an unclosed `<<` in `{text}`"))?;
            let expression = after[..end].trim();
            let value = self
                .value(expression)
                .ok_or_else(|| format!("replay doesn't know `{expression}` on a push"))?;
            out.push_str(&value);
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        Ok(out)
    }
}
