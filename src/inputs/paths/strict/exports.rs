//! Values a program can read: a variable set for one command (`SCRIPT=x.sh make`), or by
//! `export`, `env` and their kin. One that names a script, module or library that may be in the
//! checkout (`wrappers`) can make the program run a file cigen doesn't hash, so it's refused, and
//! so is exporting a variable the step set to one (`X=./x.js; export X`).

use super::lex::Word;
use super::wrappers::{exported_safe, names_the_checkout};
use super::{Parser, Refusal};

/// Commands whose `NAME=VALUE` arguments set variables a later program may read.
const SETTERS: &[&str] = &["export", "env", "declare", "typeset", "local", "readonly"];

impl Parser<'_> {
    /// Refuses a simple command (`words`) that hands a program a value naming the checkout.
    pub(super) fn check_exports(&mut self, words: &[Word], at: usize) -> Result<(), Refusal> {
        let rooted = |text: &str| self.rules.rooted(text);
        let lead = words.iter().position(|word| !word.assignment);
        let Some(lead) = lead else {
            // Only assignments: the shell keeps them, unless a later `export` hands them on, or
            // an earlier one did (`export X; X=tools/x.sh`). `X+=.sh` appends, so its value is
            // only part of what X holds.
            for word in words {
                let Some((name, value)) = word.text.split_once('=') else {
                    continue;
                };
                let name = name.trim_end_matches('+');
                if self.exported.iter().any(|exported| exported == name)
                    && !exported_safe(name, value, &rooted)
                {
                    return Err((
                        "a variable a program reads set to a file that may be in the checkout",
                        at,
                    ));
                }
                if names_the_checkout(value, &rooted) {
                    self.path_values.push(name.to_string());
                }
            }
            return Ok(());
        };
        let setter = words[lead].literal && SETTERS.contains(&words[lead].text.as_str());
        let handed_on = words[..lead]
            .iter()
            .chain(if setter { &words[lead + 1..] } else { &[] });
        for word in handed_on {
            let refused = match word.text.split_once('=') {
                Some((name, value)) => !exported_safe(name.trim_end_matches('+'), value, &rooted),
                None => {
                    if setter && words[lead].text == "export" {
                        self.exported.push(word.text.clone());
                    }
                    self.path_values.contains(&word.text)
                }
            };
            if refused {
                return Err((
                    "a variable a program reads set to a file that may be in the checkout",
                    at,
                ));
            }
        }
        Ok(())
    }
}
