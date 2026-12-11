// SPDX-License-Identifier: GPL-2.0

//! The parts of lunar's build hook protocol (version 2) used by module swap.

use std::env;
use std::fmt;
use std::fs::{
    self,
    OpenOptions, //
};
use std::io::{
    self,
    Read,
    Write, //
};
use std::path::PathBuf;

use serde::{
    Deserialize,
    Serialize,
    Serializer, //
};

pub const SCHEMA_VERSION: u32 = 2;

/// `context.json`. Fields this plugin does not read are ignored.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Context {
    pub schema_version: u32,
    pub stage: String,
    pub round: Option<u32>,
    pub plugin: Plugin,
    pub run: Run,
    pub build: Build,
    /// The features that name this plugin in their manifest, sorted.
    pub targets: Vec<String>,
    pub features: Vec<Feature>,
    pub groups: Vec<Group>,
    pub modules: Vec<Module>,
    pub facts: Option<String>,
}

impl Context {
    /// Reads the context from the file named by lunar or from stdin.
    pub fn read() -> Result<Self, String> {
        let mut text = String::new();
        match env::var_os("LUNAR_PLUGIN_CONTEXT").map(PathBuf::from) {
            Some(path) => {
                text = fs::read_to_string(&path)
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            }
            None => {
                io::stdin()
                    .read_to_string(&mut text)
                    .map_err(|error| format!("cannot read the context from stdin: {error}"))?;
            }
        }
        serde_json::from_str(&text).map_err(|error| format!("invalid context: {error}"))
    }
}

#[derive(Default, Deserialize)]
pub struct Plugin {
    pub name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Run {
    pub dir: PathBuf,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Build {
    pub sets: Vec<String>,
}

#[derive(Deserialize)]
pub struct Feature {
    pub id: String,
    #[serde(default)]
    pub generated: Vec<String>,
}

#[derive(Deserialize)]
pub struct Group {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub members: Vec<String>,
}

/// A signed replacement and its compressed frame, described by lunar.
#[derive(Deserialize)]
pub struct Module {
    pub name: String,
    pub group: String,
    pub sha256: Digest,
    pub size: u64,
    pub zst_sha256: Digest,
    pub zst_size: u64,
}

/// A SHA-256 digest passed as hex in JSON.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "String")]
pub struct Digest(pub [u8; 32]);

impl TryFrom<String> for Digest {
    type Error = &'static str;

    fn try_from(hex: String) -> Result<Self, Self::Error> {
        let mut bytes = [0; 32];
        if hex.len() != bytes.len() * 2 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("expected a 64-digit hexadecimal SHA-256 digest");
        }
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16)
                .map_err(|_| "expected a hexadecimal SHA-256 byte")?;
        }
        Ok(Self(bytes))
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl Serialize for Digest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// The answer in `result.json`. Unused stages' fields are omitted.
#[derive(Default, Serialize)]
pub struct HookResult {
    pub schema_version: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub select: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embed: Vec<Embed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<Record>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

impl HookResult {
    pub fn new() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            ..Self::default()
        }
    }

    pub fn rejected(errors: Vec<String>) -> Self {
        Self {
            errors,
            ..Self::new()
        }
    }
}

#[derive(Serialize)]
pub struct Embed {
    pub feature: String,
    pub files: Vec<String>,
    pub blobs: Vec<String>,
}

#[derive(Serialize)]
pub struct Record {
    pub groups: Vec<GroupSummary>,
    pub sets: Vec<SetSummary>,
}

#[derive(Serialize)]
pub struct GroupSummary {
    pub id: String,
    pub name: String,
    pub members: usize,
}

#[derive(Serialize)]
pub struct SetSummary {
    pub name: String,
    pub checks: usize,
    pub problems: usize,
}

/// The core creates a fresh run directory for each invocation.
pub struct RunDir(PathBuf);

impl RunDir {
    pub fn from_context(context: &Context) -> Result<Self, String> {
        let path =
            env::var_os("LUNAR_PLUGIN_OUT").map_or_else(|| context.run.dir.clone(), PathBuf::from);
        if path.as_os_str().is_empty() {
            return Err("missing run directory".to_string());
        }
        Ok(Self(path))
    }

    fn path(&self, relative: &str, create_parents: bool) -> Result<PathBuf, String> {
        validate_relative(relative)?;
        let mut path = self.0.clone();
        let mut parts = relative.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            if parts.peek().is_none() {
                break;
            }
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => return Err(format!("{} is not a directory", path.display())),
                Err(error) if create_parents && error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir(&path)
                        .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
                }
                Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
            }
        }
        Ok(path)
    }

    /// Reads a regular file by its relative name inside the run directory.
    pub fn read(&self, relative: &str) -> Result<Vec<u8>, String> {
        let path = self.path(relative, false)?;
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
        if !metadata.is_file() {
            return Err(format!("{} is not a regular file", path.display()));
        }
        fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))
    }

    /// Creates a new output, refusing existing files and links below the run root.
    pub fn write(&self, relative: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.path(relative, true)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    pub fn write_json(&self, relative: &str, value: &impl Serialize) -> Result<(), String> {
        let mut bytes = serde_json::to_vec_pretty(value)
            .map_err(|error| format!("cannot serialize {relative}: {error}"))?;
        bytes.push(b'\n');
        self.write(relative, &bytes)
    }
}

pub fn validate_relative(relative: &str) -> Result<(), String> {
    if relative
        .split('/')
        .any(|part| part.is_empty() || matches!(part, "." | "..") || part.contains(['\\', '\0']))
    {
        return Err(format!("invalid run-relative path {relative:?}"));
    }
    Ok(())
}
