//! Corrects texts with the model and the settings of the user.

use anyhow::Result;

use crate::correction::correct_text;
use crate::model::Model;
use crate::output::{Format, write_text};
use crate::settings::Settings;
use crate::user_files::{open_model, read_settings};

pub struct Corrector {
    model: Model,
    settings: Settings,
}

impl Corrector {
    pub fn open() -> Result<Self> {
        Ok(Self {
            model: open_model()?,
            settings: read_settings()?,
        })
    }

    pub fn correct(&self, text: &str, format: Format) -> Result<String> {
        let correction = correct_text(text, &self.model, &self.settings)?;
        Ok(write_text(&correction.tokens, format))
    }
}
