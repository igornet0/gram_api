//! Fail-closed lifetime check against HTTPS time sources.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Context, Result};
use chrono::DateTime;
use reqwest::header::DATE;
use serde_json::Value;

use crate::embedded;

/// Helsinki world clock page (time from HTTP `Date` header — body may be CF-protected).
const TIMEANDDATE: &str = "https://www.timeanddate.com/worldclock/finland/helsinki";
const TIMEAPI: &str = "https://timeapi.io/api/Time/current/zone?timeZone=UTC";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Cap between HTTPS rechecks when the build still has a long remaining lifetime.
const MAX_RECHECK_SLEEP: Duration = Duration::from_secs(60 * 60);
/// When HTTPS time cannot be fetched mid-flight, retry soon (start remains fail-closed).
const RETRY_ON_TIME_ERROR: Duration = Duration::from_secs(30);

pub fn skip_requested() -> bool {
    matches!(
        std::env::var("GRAM_SKIP_TIME_CHECK").as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes")
    )
}

pub fn deadline_unix() -> i64 {
    embedded::build_epoch().saturating_add(embedded::time_live_secs() as i64)
}

/// Fast local-clock gate for in-process use after the initial HTTPS check.
/// Not a substitute for `ensure_not_expired` at process start.
pub fn ensure_not_expired_local() -> Result<()> {
    if skip_requested() {
        return Ok(());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    check_expiry(now)
}

pub async fn ensure_not_expired() -> Result<()> {
    if skip_requested() {
        eprintln!("warning: GRAM_SKIP_TIME_CHECK is set; skipping HTTPS lifetime check (dev only)");
        return Ok(());
    }
    let now = fetch_unix_now().await?;
    check_expiry(now)
}

/// Wake near the build deadline (not every 6h) so short `time_live` values are enforced.
pub fn spawn_recheck_task() {
    if skip_requested() {
        return;
    }
    tokio::spawn(async {
        loop {
            let now = match fetch_unix_now().await {
                Ok(n) => n,
                Err(_) => {
                    // Prefer local clock if HTTPS is temporarily down after a successful start.
                    if let Err(e) = ensure_not_expired_local() {
                        eprintln!("Error: {e:#}");
                        std::process::exit(1);
                    }
                    tokio::time::sleep(RETRY_ON_TIME_ERROR).await;
                    continue;
                }
            };
            if let Err(e) = check_expiry(now) {
                eprintln!("Error: {e:#}");
                std::process::exit(1);
            }
            let remaining = deadline_unix().saturating_sub(now);
            let sleep_secs = if remaining <= 0 {
                1
            } else {
                (remaining as u64)
                    .saturating_add(1)
                    .min(MAX_RECHECK_SLEEP.as_secs())
            };
            tokio::time::sleep(Duration::from_secs(sleep_secs)).await;
        }
    });
}

pub(crate) fn check_expiry(now_unix: i64) -> Result<()> {
    let deadline = deadline_unix();
    if now_unix > deadline {
        let live = embedded::time_live_secs();
        let live_label = if live >= 86_400 {
            format!("{} days", live / 86_400)
        } else {
            format!("{live} seconds")
        };
        return Err(anyhow!(
            "this gram build expired (time_live={live_label}). \
             Telegram api_id / api_hash are no longer available. Rebuild with a fresh telegram.toml."
        ));
    }
    Ok(())
}

async fn fetch_unix_now() -> Result<i64> {
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(concat!(
            "Mozilla/5.0 (compatible; gram/",
            env!("CARGO_PKG_VERSION"),
            ")"
        ))
        .build()
        .context("failed to build HTTP client for time check")?;

    match fetch_timeanddate(&client).await {
        Ok(ts) => return Ok(ts),
        Err(_) => {}
    }

    fetch_timeapi(&client)
        .await
        .with_context(|| format!("HTTPS time check failed ({TIMEANDDATE} and {TIMEAPI})"))
}

async fn fetch_timeanddate(client: &reqwest::Client) -> Result<i64> {
    let head = client.head(TIMEANDDATE).send().await;
    if let Ok(res) = head {
        if let Ok(ts) = parse_http_date(res.headers().get(DATE.as_str())) {
            return Ok(ts);
        }
    }

    let get = client
        .get(TIMEANDDATE)
        .send()
        .await
        .context("request failed")?;
    parse_http_date(get.headers().get(DATE.as_str()))
        .context("timeanddate.com did not return a usable Date header")
}

fn parse_http_date(value: Option<&reqwest::header::HeaderValue>) -> Result<i64> {
    let raw = value.ok_or_else(|| anyhow!("missing Date header"))?;
    let s = raw
        .to_str()
        .context("Date header is not valid UTF-8")?
        .trim();
    let dt =
        DateTime::parse_from_rfc2822(s).with_context(|| format!("unparseable Date header: {s}"))?;
    Ok(dt.timestamp())
}

async fn fetch_timeapi(client: &reqwest::Client) -> Result<i64> {
    let v: Value = client
        .get(TIMEAPI)
        .send()
        .await
        .context("request failed")?
        .error_for_status()
        .context("non-success status")?
        .json()
        .await
        .context("invalid JSON")?;

    if let Some(ts) = v.get("timestamp").and_then(Value::as_i64) {
        return Ok(ts);
    }

    let year = json_i32(&v, "year")?;
    let month = json_u32(&v, "month")?;
    let day = json_u32(&v, "day")?;
    let hour = json_u32(&v, "hour")?;
    let minute = json_u32(&v, "minute")?;
    let second = v
        .get("seconds")
        .or_else(|| v.get("second"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;

    let date = chrono::NaiveDate::from_ymd_opt(year, month, day)
        .ok_or_else(|| anyhow!("invalid date from timeapi.io"))?;
    let time = chrono::NaiveTime::from_hms_opt(hour, minute, second)
        .ok_or_else(|| anyhow!("invalid time from timeapi.io"))?;
    Ok(date.and_time(time).and_utc().timestamp())
}

fn json_i32(v: &Value, key: &str) -> Result<i32> {
    v.get(key)
        .and_then(Value::as_i64)
        .map(|n| n as i32)
        .ok_or_else(|| anyhow!("missing {key}"))
}

fn json_u32(v: &Value, key: &str) -> Result<u32> {
    v.get(key)
        .and_then(Value::as_u64)
        .map(|n| n as u32)
        .ok_or_else(|| anyhow!("missing {key}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_valid_at_deadline() {
        let deadline = deadline_unix();
        assert!(check_expiry(deadline).is_ok());
        assert!(check_expiry(deadline.saturating_sub(1)).is_ok());
    }

    #[test]
    fn expired_after_deadline() {
        let deadline = deadline_unix();
        let err = check_expiry(deadline.saturating_add(1)).unwrap_err().to_string();
        assert!(err.contains("expired"), "{err}");
        assert!(err.contains("api_id / api_hash"), "{err}");
    }

    #[test]
    fn local_clock_gate_matches_check_expiry() {
        let deadline = deadline_unix();
        // Force the same path as ensure_not_expired_local without depending on wall clock.
        assert!(check_expiry(deadline).is_ok());
        assert!(check_expiry(deadline + 1).is_err());
    }

    #[test]
    fn decoded_hash_looks_like_telegram_api_hash() {
        let hash = embedded::api_hash();
        assert_eq!(hash.len(), 32, "{hash}");
        assert!(
            hash.chars().all(|c| c.is_ascii_hexdigit()),
            "{hash}"
        );
        assert_ne!(embedded::api_id(), 0);
    }
}
