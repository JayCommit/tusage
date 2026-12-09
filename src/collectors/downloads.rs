use crate::collectors::common::note_skipped_file;
use crate::collectors::cursor;
use crate::collectors::exports::{self, ExportFormat};
use crate::model::UsageEvent;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const MAX_EXPORT_FILE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct CandidateExport {
    pub path: PathBuf,
    pub hint: &'static str,
}

pub fn find_candidate_exports(dir: &Path) -> Vec<CandidateExport> {
    let mut found = Vec::new();
    if !dir.is_dir() {
        return found;
    }

    for entry in WalkDir::new(dir)
        .max_depth(2)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let meta = match entry.metadata() {
            Ok(m) if m.len() > 0 && m.len() <= MAX_EXPORT_FILE_BYTES => m,
            _ => continue,
        };
        let _ = meta;

        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        if ext == "csv" && (name.contains("cursor") || name.contains("usage")) {
            found.push(CandidateExport {
                path: p.to_path_buf(),
                hint: "cursor-csv",
            });
        } else if ext == "zip" || ext == "json" {
            let hint = if name.contains("chatgpt") || name.contains("openai") {
                Some("chatgpt")
            } else if name.contains("claude") || name.contains("anthropic") {
                Some("claude-web")
            } else if name.contains("grok") || name.contains("xai") {
                Some("grok")
            } else if name.contains("takeout")
                || name.contains("gemini")
                || name == "myactivity.json"
            {
                Some("gemini-takeout")
            } else if name == "conversations.json" {
                Some("auto")
            } else {
                None
            };

            if let Some(h) = hint {
                found.push(CandidateExport {
                    path: p.to_path_buf(),
                    hint: h,
                });
            }
        }
    }

    found
}

pub fn collect_candidate(cand: &CandidateExport) -> Option<(String, Vec<UsageEvent>)> {
    if cand.hint == "cursor-csv" {
        let evs = cursor::collect_path(&cand.path)
            .inspect_err(|err| note_skipped_file(&cand.path, err))
            .ok()?;
        if evs.is_empty() {
            return None;
        }
        return Some(("cursor-csv".to_string(), evs));
    }

    let (src, evs) = exports::import_export(&cand.path, ExportFormat::Auto).ok()?;
    if evs.is_empty() {
        return None;
    }
    Some((src, evs))
}
