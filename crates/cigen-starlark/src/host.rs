//! cigen, at the other end of the pipe: the only way the evaluator reaches a file.

use crate::protocol::{In, Out};
use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;
use std::cell::RefCell;
use std::io::{BufRead, Write};

pub struct Host {
    input: RefCell<Box<dyn BufRead>>,
    output: RefCell<Box<dyn Write>>,
}

impl Host {
    pub fn new(input: Box<dyn BufRead>, output: Box<dyn Write>) -> Self {
        Self {
            input: RefCell::new(input),
            output: RefCell::new(output),
        }
    }

    pub fn send(&self, message: &Out) -> Result<()> {
        let mut output = self.output.borrow_mut();
        serde_json::to_writer(&mut *output, message)?;
        output.write_all(b"\n")?;
        output.flush()?;
        Ok(())
    }

    pub fn receive(&self) -> Result<In> {
        let mut line = String::new();
        if self.input.borrow_mut().read_line(&mut line)? == 0 {
            bail!("cigen closed the pipe");
        }
        Ok(serde_json::from_str(&line)?)
    }

    /// cigen's answer to `request`.
    pub fn ask<T: DeserializeOwned>(&self, request: &Out) -> Result<T> {
        self.send(request)?;
        match self.receive()? {
            In::Ok(value) => Ok(serde_json::from_value(value)?),
            In::Error(message) => Err(anyhow!(message)),
            In::Evaluate { .. } => bail!("cigen sent `evaluate` in answer to a request"),
        }
    }
}
