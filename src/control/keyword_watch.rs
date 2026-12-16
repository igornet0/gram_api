//! Keyword watch: background loop over live TDLib updates for a started account.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::account::{Account, TelegramClientUpdate};

const MAX_HITS: usize = 200;

#[derive(Clone, Debug, Serialize)]
pub struct WatchHit {
    pub chat_id: i64,
    pub message_id: i64,
    pub text: String,
    pub matched: Vec<String>,
    pub sender_id: Option<i64>,
    pub at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct WatchStatus {
    pub running: bool,
    pub chat_id: Option<i64>,
    pub keywords: Vec<String>,
    pub hits: usize,
}

struct WatchEntry {
    chat_id: i64,
    keywords: Vec<String>,
    hits: Arc<Mutex<VecDeque<WatchHit>>>,
    abort: JoinHandle<()>,
}

#[derive(Default)]
pub struct KeywordWatchStore {
    inner: Mutex<HashMap<String, WatchEntry>>,
}

impl KeywordWatchStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&self, account_key: &str) -> WatchStatus {
        let g = self.inner.lock().unwrap();
        match g.get(account_key) {
            Some(e) => WatchStatus {
                running: true,
                chat_id: Some(e.chat_id),
                keywords: e.keywords.clone(),
                hits: e.hits.lock().unwrap().len(),
            },
            None => WatchStatus {
                running: false,
                chat_id: None,
                keywords: vec![],
                hits: 0,
            },
        }
    }

    pub fn hits(&self, account_key: &str, limit: usize) -> Vec<WatchHit> {
        let g = self.inner.lock().unwrap();
        let Some(e) = g.get(account_key) else {
            return vec![];
        };
        let hits = e.hits.lock().unwrap();
        hits.iter().rev().take(limit.max(1)).cloned().collect()
    }

    pub fn stop(&self, account_key: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(e) = g.remove(account_key) {
            e.abort.abort();
        }
    }

    pub fn start(
        &self,
        account_key: String,
        account: Arc<Account>,
        chat_id: i64,
        keywords: Vec<String>,
    ) -> Result<(), String> {
        let keywords: Vec<String> = keywords
            .into_iter()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .collect();
        if keywords.is_empty() {
            return Err("at least one keyword required".into());
        }

        self.stop(&account_key);

        let hits: Arc<Mutex<VecDeque<WatchHit>>> = Arc::new(Mutex::new(VecDeque::new()));
        let keywords_task = keywords.clone();
        let hits_task = hits.clone();
        let key_log = account_key.clone();
        let mut rx = account.subscribe();

        let abort = tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(TelegramClientUpdate::MessageReceived {
                        chat_id: cid,
                        message_id,
                        sender_id,
                        text,
                        is_outgoing,
                        timestamp,
                    }) => {
                        if is_outgoing || cid.0 != chat_id {
                            continue;
                        }
                        let Some(text) = text else { continue };
                        let lower = text.to_ascii_lowercase();
                        let matched: Vec<String> = keywords_task
                            .iter()
                            .filter(|k| lower.contains(&k.to_ascii_lowercase()))
                            .cloned()
                            .collect();
                        if matched.is_empty() {
                            continue;
                        }
                        let preview: String = text.chars().take(120).collect();
                        eprintln!(
                            "gram watch hit: account={key_log} chat={} matched={matched:?} text={preview}",
                            cid.0
                        );
                        let hit = WatchHit {
                            chat_id: cid.0,
                            message_id: message_id.0,
                            text,
                            matched,
                            sender_id,
                            at: timestamp.to_rfc3339(),
                        };
                        let mut q = hits_task.lock().unwrap();
                        q.push_back(hit);
                        while q.len() > MAX_HITS {
                            q.pop_front();
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        self.inner.lock().unwrap().insert(
            account_key,
            WatchEntry {
                chat_id,
                keywords,
                hits,
                abort,
            },
        );
        Ok(())
    }
}
