use crate::{ToolError, tools::ToolOutput};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) struct Audit(Option<File>);
impl Audit {
    pub fn open(path: Option<&Path>) -> io::Result<Self> {
        Ok(Self(
            path.map(|p| OpenOptions::new().create(true).append(true).open(p))
                .transpose()?,
        ))
    }
    pub fn record(
        &mut self,
        name: &str,
        args: &Value,
        started: SystemTime,
        elapsed: Duration,
        result: &Result<ToolOutput, ToolError>,
    ) -> io::Result<()> {
        let Some(file) = &mut self.0 else {
            return Ok(());
        };
        let mut summary = serde_json::Map::new();
        if let Some(args) = args.as_object() {
            for (key, value) in args {
                let short = match value {
                    Value::Object(o) => json!({"fields":o.len()}),
                    Value::Array(a) if a.len() > 4 => json!({"length":a.len()}),
                    Value::String(s) => Value::String(s.chars().take(160).collect()),
                    other => other.clone(),
                };
                summary.insert(key.clone(), short);
            }
        }
        let error = result.as_ref().err();
        let data = result.as_ref().ok().map(|r| &r.data);
        let entry = json!({"time_unix_ms":started.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
            "tool":name,"arguments":summary,"elapsed_ms":elapsed.as_millis(),"success":result.is_ok(),"error_code":error.map(|e|e.code),
            "error_message":error.map(|e|&e.message),"state_rev":data.and_then(|d|d.get("state_rev")),"confirmed_frame":data.and_then(|d|d.get("confirmed_frame"))});
        writeln!(file, "{entry}")?;
        file.flush()
    }
}
