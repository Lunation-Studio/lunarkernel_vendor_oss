// SPDX-License-Identifier: GPL-2.0

//! Errors as a chain of messages, outermost first. The alternate form (`{:#}`) joins the chain
//! with `": "` and the plain form prints the outermost message, as lunar prints its own errors,
//! so that a message the plugin reports reads as the one lunar wrote before the scan moved here.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    chain: Vec<String>,
    /// Whether an input could not be read, as against read and found wrong.
    unreadable: bool,
    /// The code of a finding, with the object it is about, when the error is one.
    code: Option<Coded>,
}

/// The code of a problem that is a finding of a gate, and the object it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coded {
    pub code: &'static str,
    pub object: Option<String>,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn msg(message: impl fmt::Display) -> Self {
        Self {
            chain: vec![message.to_string()],
            unreadable: false,
            code: None,
        }
    }

    /// An error of an input that cannot be read.
    pub fn unreadable(message: impl fmt::Display) -> Self {
        Self {
            unreadable: true,
            ..Self::msg(message)
        }
    }

    /// The error as a finding with `code` about `object`.
    pub fn coded(self, code: &'static str, object: Option<String>) -> Self {
        Self {
            code: Some(Coded { code, object }),
            ..self
        }
    }

    /// Whether an input could not be read.
    pub fn is_unreadable(&self) -> bool {
        self.unreadable
    }

    /// The code of the finding the error is, if it is one.
    pub fn code(&self) -> Option<&Coded> {
        self.code.as_ref()
    }

    /// The messages of the error, outermost first.
    pub fn chain(&self) -> &[String] {
        &self.chain
    }

    fn context(mut self, context: impl fmt::Display) -> Self {
        self.chain.insert(0, context.to_string());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if formatter.alternate() {
            formatter.write_str(&self.chain.join(": "))
        } else {
            formatter.write_str(self.chain.first().map_or("", String::as_str))
        }
    }
}

impl From<fmt::Error> for Error {
    fn from(error: fmt::Error) -> Self {
        Self::msg(error)
    }
}

impl From<std::num::ParseIntError> for Error {
    fn from(error: std::num::ParseIntError) -> Self {
        Self::msg(error)
    }
}

impl From<std::num::TryFromIntError> for Error {
    fn from(error: std::num::TryFromIntError) -> Self {
        Self::msg(error)
    }
}

impl From<std::array::TryFromSliceError> for Error {
    fn from(error: std::array::TryFromSliceError) -> Self {
        Self::msg(error)
    }
}

impl From<std::str::Utf8Error> for Error {
    fn from(error: std::str::Utf8Error) -> Self {
        Self::msg(error)
    }
}

impl From<std::string::FromUtf8Error> for Error {
    fn from(error: std::string::FromUtf8Error) -> Self {
        Self::msg(error)
    }
}

impl From<object::read::Error> for Error {
    fn from(error: object::read::Error) -> Self {
        Self::msg(error)
    }
}

/// Adds a message in front of an error, or turns `None` into one.
pub trait Context<T> {
    fn context<C: fmt::Display>(self, context: C) -> Result<T>;

    fn with_context<C: fmt::Display, F: FnOnce() -> C>(self, context: F) -> Result<T>;
}

impl<T, E: Into<Error>> Context<T> for std::result::Result<T, E> {
    fn context<C: fmt::Display>(self, context: C) -> Result<T> {
        self.map_err(|error| error.into().context(context))
    }

    fn with_context<C: fmt::Display, F: FnOnce() -> C>(self, context: F) -> Result<T> {
        self.map_err(|error| error.into().context(context()))
    }
}

impl<T> Context<T> for Option<T> {
    fn context<C: fmt::Display>(self, context: C) -> Result<T> {
        self.ok_or_else(|| Error::msg(context))
    }

    fn with_context<C: fmt::Display, F: FnOnce() -> C>(self, context: F) -> Result<T> {
        self.ok_or_else(|| Error::msg(context()))
    }
}

/// Returns an error with the formatted message.
macro_rules! bail {
    ($($arg:tt)*) => {
        return Err($crate::error::Error::msg(format!($($arg)*)))
    };
}

/// Returns an error with the formatted message unless the condition holds.
macro_rules! ensure {
    ($cond:expr, $($arg:tt)*) => {
        if !$cond {
            bail!($($arg)*);
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alternate_form_joins_the_chain() {
        let error: Result<()> = Err(Error::msg("inner"));
        let error = error.context("middle").context("outer").unwrap_err();
        assert_eq!(format!("{error:#}"), "outer: middle: inner");
        assert_eq!(format!("{error}"), "outer");
        let none: Option<()> = None;
        assert_eq!(format!("{:#}", none.context("gone").unwrap_err()), "gone");
    }

    #[test]
    fn the_kind_and_the_code_survive_a_context() {
        let error: Result<()> = Err(Error::unreadable("inner").coded("x.code", None));
        let error = error.context("outer").unwrap_err();
        assert!(error.is_unreadable());
        assert_eq!(error.code().map(|coded| coded.code), Some("x.code"));
        assert_eq!(error.chain(), ["outer", "inner"]);
        assert!(!Error::msg("plain").is_unreadable());
    }
}
