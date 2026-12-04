//! Asking `GET /api/v1/accepted-findings` which findings of the app a team accepted in
//! Mortise Cloud, until an end date (`mortise-cloud/docs/spec/03-ingest-api.md`).
//!
//! `mortise check` asks only when `MORTISE_TOKEN` is set. The request names the repository
//! and the app folder, as `mortise push` sends them, and nothing else. When the cloud does
//! not answer as it should, every finding counts, as without the cloud.

use std::collections::BTreeMap;

use jiff::civil::Date;
use mortise_core::{AppSnapshot, finding_key, read_repository};
use serde_json::Value;

use crate::push::{self, Cloud};
use crate::send::Outcome;
use crate::{github, say, strings};

const ACCEPTED_FINDINGS: &str = "/api/v1/accepted-findings";

/// For each finding of `app`, in order, the last day that Mortise Cloud accepts it. `None`
/// for a finding that counts. Without a token or without a finding, asks nothing.
pub(crate) fn read(app: &AppSnapshot) -> Vec<Option<Date>> {
    let none = vec![None; app.findings.list.len()];
    if none.is_empty() {
        return none;
    }
    let cloud = match Cloud::read() {
        Ok(Some(cloud)) => cloud,
        Ok(None) => return none,
        Err(message) => {
            say(&message);
            say(strings::ACCEPTED_NOT_ASKED);
            return none;
        }
    };
    // As `mortise push` sends it: only on GitHub Actions.
    let repository = github::repository();
    let app_path = push::app_path(read_repository(&app.root).as_ref());
    let query: Vec<String> = repository
        .map(|repository| format!("repository={}", encode(&repository)))
        .into_iter()
        .chain([format!("app_path={}", encode(&app_path))])
        .collect();
    let reason = match cloud.send(&format!("{ACCEPTED_FINDINGS}?{}", query.join("&")), None) {
        Outcome::Accepted { answer } => match accepted(&answer) {
            Some(accepted) if accepted.is_empty() => return none,
            Some(accepted) => {
                // The cloud lists only what is accepted today. An answer kept somewhere on
                // the way could be older, so an acceptance that ended does not count.
                let today = jiff::Timestamp::now()
                    .to_zoned(jiff::tz::TimeZone::UTC)
                    .date();
                return app
                    .findings
                    .list
                    .iter()
                    .map(|finding| {
                        finding_key(&app.root, finding)
                            .and_then(|key| accepted.get(key.as_str()).copied())
                            .filter(|until| *until >= today)
                    })
                    .collect();
            }
            None => {
                say(strings::ACCEPTED_ANSWER_NOT_READ);
                return none;
            }
        },
        Outcome::NotTaken { status, problem } | Outcome::Refused { status, problem } => {
            strings::http_answer(status, &problem.summary())
        }
        Outcome::Unreachable { reason } => reason,
    };
    say(&strings::accepted_not_read(&cloud.hide(&reason)));
    none
}

/// `{ "findings": [{ "key": "...", "until": "2027-01-31" }] }`. `None` for any other shape,
/// so that no finding is skipped on an answer that is not understood.
fn accepted(answer: &Value) -> Option<BTreeMap<&str, Date>> {
    answer["findings"]
        .as_array()?
        .iter()
        .map(|item| {
            let until = item["until"].as_str().filter(|until| until.len() == 10)?;
            Some((item["key"].as_str()?, until.parse().ok()?))
        })
        .collect()
}

/// `text` as a value of a query: every byte but a letter, a digit and `-._~` escaped.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}
