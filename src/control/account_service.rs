//! Account registry + auth flows over library [`Account`] (TDLib).

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::account::{
    Account, DownloadedFile, ListChatsResponse, TdlibCredentials, TelegramAccountId,
    TelegramAccountProfile, TelegramAccountStatus, TelegramChat, TelegramMessage,
};

use super::config::GramConfig;
use super::keyword_watch::{KeywordWatchStore, WatchHit, WatchStatus};
use super::paths::{normalize_phone, sanitize_key, GramPaths};
use super::ControlError;

#[derive(Clone, Copy, Debug)]
enum AuthWait {
    Boot,
    AfterPhone,
    AfterCode,
    AfterPassword,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountRecord {
    pub key: String,
    pub phone: String,
    pub account_id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AccountView {
    pub key: String,
    pub phone: String,
    pub status: String,
    pub display_name: Option<String>,
    pub username: Option<String>,
    pub data_dir: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthPhase {
    PhoneRequired,
    CodeRequired,
    PasswordRequired,
    RegistrationRequired,
    Authorized,
    Error,
}

#[derive(Clone, Debug)]
pub struct LoginRequest {
    pub phone: String,
    pub code: Option<String>,
    pub password: Option<String>,
    pub first_name: Option<String>,
}

/// How to obtain missing auth secrets.
pub enum LoginPrompts<'a> {
    None,
    Interactive {
        code: &'a mut (dyn FnMut() -> Result<String, ControlError> + Send),
        password: &'a mut (dyn FnMut() -> Result<String, ControlError> + Send),
        first_name: &'a mut (dyn FnMut() -> Result<String, ControlError> + Send),
    },
}

#[derive(Clone, Debug)]
pub struct LoginResult {
    pub key: String,
    pub phase: AuthPhase,
    pub message: String,
    pub view: Option<AccountView>,
}

pub struct AccountService {
    paths: GramPaths,
    config: GramConfig,
    /// Live clients held by UI / long-running start.
    live: Mutex<HashMap<String, Arc<Account>>>,
    watches: KeywordWatchStore,
}

impl AccountService {
    pub fn new(paths: GramPaths, config: GramConfig) -> Result<Self, ControlError> {
        paths.ensure()?;
        Ok(Self {
            paths,
            config,
            live: Mutex::new(HashMap::new()),
            watches: KeywordWatchStore::new(),
        })
    }

    pub fn list(&self) -> Result<Vec<AccountRecord>, ControlError> {
        let dir = self.paths.accounts();
        let mut out = Vec::new();
        if !dir.exists() {
            return Ok(out);
        }
        for entry in fs::read_dir(&dir).map_err(|e| ControlError::Io(e.to_string()))? {
            let entry = entry.map_err(|e| ControlError::Io(e.to_string()))?;
            let meta = entry.path().join("account.toml");
            if meta.is_file() {
                let raw = fs::read_to_string(&meta).map_err(|e| ControlError::Io(e.to_string()))?;
                let rec: AccountRecord =
                    toml::from_str(&raw).map_err(|e| ControlError::Config(e.to_string()))?;
                out.push(rec);
            }
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(out)
    }

    pub fn credentials(&self) -> Result<TdlibCredentials, ControlError> {
        #[cfg(feature = "embedded-telegram")]
        {
            crate::expiry::ensure_not_expired_local()
                .map_err(|e| ControlError::Unavailable(e.to_string()))?;
        }
        let id = self.config.telegram.api_id.unwrap_or(0);
        let hash = self.config.telegram.api_hash.clone().unwrap_or_default();
        if id == 0 || hash.is_empty() {
            return Err(ControlError::Config(
                "Telegram application credentials missing. Set [telegram] api_id / api_hash in ~/.gram/config.toml or TELEGRAM_API_ID / TELEGRAM_API_HASH".into(),
            ));
        }
        Ok(TdlibCredentials {
            api_id: id,
            api_hash: hash,
            use_test_dc: self.config.telegram.use_test_dc,
        })
    }

    fn open_account(&self, rec: &AccountRecord) -> Result<Account, ControlError> {
        let uuid = Uuid::parse_str(&rec.account_id)
            .map_err(|e| ControlError::Config(format!("invalid account_id: {e}")))?;
        let session = self.paths.account_session(&rec.key);
        Ok(Account::with_id(
            TelegramAccountId(uuid),
            session,
            self.credentials()?,
        ))
    }

    pub fn ensure_record(&self, phone: &str) -> Result<AccountRecord, ControlError> {
        let phone = normalize_phone(phone);
        let key = sanitize_key(&phone);
        let meta = self.paths.account_meta(&key);
        if meta.is_file() {
            let raw = fs::read_to_string(&meta).map_err(|e| ControlError::Io(e.to_string()))?;
            return toml::from_str(&raw).map_err(|e| ControlError::Config(e.to_string()));
        }
        let dir = self.paths.account(&key);
        fs::create_dir_all(self.paths.account_session(&key))
            .map_err(|e| ControlError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
        let rec = AccountRecord {
            key: key.clone(),
            phone,
            account_id: Uuid::now_v7().to_string(),
            display_name: None,
            username: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.write_meta(&rec)?;
        Ok(rec)
    }

    pub fn load_record(&self, key: &str) -> Result<AccountRecord, ControlError> {
        let key = sanitize_key(key);
        let path = self.paths.account_meta(&key);
        let raw = fs::read_to_string(&path)
            .map_err(|_| ControlError::NotFound(format!("account `{key}` not found")))?;
        toml::from_str(&raw).map_err(|e| ControlError::Config(e.to_string()))
    }

    fn write_meta(&self, rec: &AccountRecord) -> Result<(), ControlError> {
        let path = self.paths.account_meta(&rec.key);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| ControlError::Io(e.to_string()))?;
        }
        let raw = toml::to_string_pretty(rec).map_err(|e| ControlError::Config(e.to_string()))?;
        fs::write(&path, raw).map_err(|e| ControlError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    fn phase_from_status(status: TelegramAccountStatus) -> AuthPhase {
        match status {
            TelegramAccountStatus::WaitPhoneNumber
            | TelegramAccountStatus::Created
            | TelegramAccountStatus::Initializing => AuthPhase::PhoneRequired,
            TelegramAccountStatus::WaitCode => AuthPhase::CodeRequired,
            TelegramAccountStatus::WaitPassword => AuthPhase::PasswordRequired,
            TelegramAccountStatus::WaitRegistration => AuthPhase::RegistrationRequired,
            TelegramAccountStatus::Ready => AuthPhase::Authorized,
            _ => AuthPhase::Error,
        }
    }

    fn auth_wait_pending(mode: AuthWait, status: TelegramAccountStatus) -> bool {
        match mode {
            AuthWait::Boot => {
                matches!(
                    status,
                    TelegramAccountStatus::Created | TelegramAccountStatus::Initializing
                )
            }
            AuthWait::AfterPhone => matches!(
                status,
                TelegramAccountStatus::Created
                    | TelegramAccountStatus::Initializing
                    | TelegramAccountStatus::WaitPhoneNumber
            ),
            AuthWait::AfterCode => matches!(
                status,
                TelegramAccountStatus::Created
                    | TelegramAccountStatus::Initializing
                    | TelegramAccountStatus::WaitPhoneNumber
                    | TelegramAccountStatus::WaitCode
            ),
            AuthWait::AfterPassword => matches!(
                status,
                TelegramAccountStatus::Created
                    | TelegramAccountStatus::Initializing
                    | TelegramAccountStatus::WaitPhoneNumber
                    | TelegramAccountStatus::WaitCode
                    | TelegramAccountStatus::WaitPassword
            ),
        }
    }

    async fn wait_for_auth_transition(
        account: &Account,
        timeout: Duration,
        mode: AuthWait,
        timeout_msg: &str,
    ) -> Result<(TelegramAccountStatus, AuthPhase), ControlError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let status = account.auth_state().await;
            if !Self::auth_wait_pending(mode, status) {
                return Ok((status, Self::phase_from_status(status)));
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(ControlError::Unavailable(timeout_msg.into()));
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    fn pending_login(rec: &AccountRecord, phase: AuthPhase, message: &str) -> LoginResult {
        LoginResult {
            key: rec.key.clone(),
            phase,
            message: message.into(),
            view: None,
        }
    }

    async fn abort_login(&self, key: &str, account: Arc<Account>) {
        self.live_remove(key);
        let _ = account.shutdown().await;
    }

    async fn login_account(&self, rec: &AccountRecord) -> Result<Arc<Account>, ControlError> {
        let key = rec.key.clone();
        if let Some(live) = self.live_get(&key) {
            return Ok(live);
        }
        let account = Arc::new(self.open_account(rec)?);
        account.start().await?;
        self.live_insert(key, account.clone());
        Ok(account)
    }

    /// Interactive / stepwise login using library Account.
    pub async fn login(
        &self,
        req: LoginRequest,
        mut prompts: LoginPrompts<'_>,
    ) -> Result<LoginResult, ControlError> {
        let rec = self.ensure_record(&req.phone)?;
        let key = rec.key.clone();

        // HTTP UI is multi-request: keep one live TDLib client across phone → code → 2FA.
        if Self::is_http_login(&prompts) {
            return self.login_http(req, rec).await;
        }

        if req.code.as_ref().is_some_and(|c| !c.trim().is_empty()) && !self.live_contains(&key) {
            return Err(ControlError::Unavailable(
                "login session expired — enter phone again".into(),
            ));
        }
        if req.password.as_ref().is_some_and(|p| !p.is_empty()) && !self.live_contains(&key) {
            return Err(ControlError::Unavailable(
                "login session expired — enter phone again".into(),
            ));
        }
        let account = self.login_account(&rec).await?;

        let mut phase = if matches!(
            account.auth_state().await,
            TelegramAccountStatus::Created | TelegramAccountStatus::Initializing
        ) {
            let (_, p) = Self::wait_for_auth_transition(
                &account,
                Duration::from_secs(60),
                AuthWait::Boot,
                "timed out waiting for TDLib auth state",
            )
            .await?;
            p
        } else {
            Self::phase_from_status(account.auth_state().await)
        };

        if phase == AuthPhase::Authorized {
            return self.finish_authorized(&rec, &account).await;
        }

        if phase == AuthPhase::PhoneRequired {
            account.submit_phone(rec.phone.clone()).await?;
            if !Self::wants_inline_code_step(&req, &prompts) {
                return Ok(Self::pending_login(
                    &rec,
                    AuthPhase::CodeRequired,
                    "Enter the code sent to your Telegram app",
                ));
            }
            let (_, p) = Self::wait_for_auth_transition(
                &account,
                Duration::from_secs(120),
                AuthWait::AfterPhone,
                "timed out waiting for authentication code prompt",
            )
            .await?;
            phase = p;
        }

        if phase == AuthPhase::CodeRequired {
            let code = if let Some(c) = req.code.clone().filter(|c| !c.trim().is_empty()) {
                c
            } else if let LoginPrompts::Interactive { code, .. } = &mut prompts {
                code()?
            } else if let Ok(c) = std::env::var("GRAM_AUTH_CODE") {
                if c.trim().is_empty() {
                    return Ok(Self::pending_login(
                        &rec,
                        AuthPhase::CodeRequired,
                        "Enter the code sent to your Telegram app",
                    ));
                }
                c
            } else {
                return Ok(Self::pending_login(
                    &rec,
                    AuthPhase::CodeRequired,
                    "Enter the code sent to your Telegram app",
                ));
            };
            account
                .submit_code(code.trim().to_string())
                .await
                .map_err(|e| ControlError::Auth(format!("invalid authentication code ({e})")))?;
            let (_, p) = Self::wait_for_auth_transition(
                &account,
                Duration::from_secs(120),
                AuthWait::AfterCode,
                "timed out waiting after authentication code",
            )
            .await?;
            phase = p;
        }

        if phase == AuthPhase::PasswordRequired {
            let password = if let Some(p) = req.password.clone().filter(|p| !p.is_empty()) {
                p
            } else if let LoginPrompts::Interactive { password, .. } = &mut prompts {
                password()?
            } else if let Ok(p) = std::env::var("GRAM_2FA_PASSWORD") {
                if p.is_empty() {
                    return Ok(Self::pending_login(
                        &rec,
                        AuthPhase::PasswordRequired,
                        "2FA password required",
                    ));
                }
                p
            } else {
                return Ok(Self::pending_login(
                    &rec,
                    AuthPhase::PasswordRequired,
                    "2FA password required",
                ));
            };
            account
                .submit_password(password)
                .await
                .map_err(|e| ControlError::Auth(format!("2FA failed ({e})")))?;
            let (_, p) = Self::wait_for_auth_transition(
                &account,
                Duration::from_secs(120),
                AuthWait::AfterPassword,
                "timed out waiting after 2FA password",
            )
            .await?;
            phase = p;
        }

        if phase == AuthPhase::RegistrationRequired {
            let first = if let Some(n) = req.first_name.clone().filter(|n| !n.trim().is_empty()) {
                n
            } else if let LoginPrompts::Interactive { first_name, .. } = &mut prompts {
                first_name()?
            } else {
                return Ok(Self::pending_login(
                    &rec,
                    AuthPhase::RegistrationRequired,
                    "registration first name required",
                ));
            };
            account.register_user(first, None).await?;
            let (_, p) = Self::wait_for_auth_transition(
                &account,
                Duration::from_secs(120),
                AuthWait::AfterPassword,
                "timed out waiting after registration",
            )
            .await?;
            phase = p;
        }

        if phase == AuthPhase::Authorized {
            return self.finish_authorized(&rec, &account).await;
        }

        self.abort_login(&rec.key, account).await;
        Err(ControlError::Auth(format!(
            "authentication incomplete (phase={phase:?})"
        )))
    }

    /// One HTTP request = one auth step. Never re-send phone when submitting a code.
    async fn login_http(
        &self,
        req: LoginRequest,
        rec: AccountRecord,
    ) -> Result<LoginResult, ControlError> {
        let key = rec.key.clone();
        let has_code = req.code.as_ref().is_some_and(|c| !c.trim().is_empty());
        let has_password = req.password.as_ref().is_some_and(|p| !p.is_empty());
        let has_name = req
            .first_name
            .as_ref()
            .is_some_and(|n| !n.trim().is_empty());

        if (has_code || has_password || has_name) && !self.live_contains(&key) {
            return Err(ControlError::Unavailable(
                "login session expired — enter phone again".into(),
            ));
        }

        let account = self.login_account(&rec).await?;
        Self::ensure_boot(&account).await?;

        let status = account.auth_state().await;
        let phase = Self::phase_from_status(status);
        eprintln!(
            "gram login_http: key={key} status={status} phase={phase:?} has_code={has_code} has_password={has_password}"
        );

        if phase == AuthPhase::Authorized {
            return self.finish_authorized(&rec, &account).await;
        }

        // Step: 2FA password
        if has_password {
            if phase == AuthPhase::CodeRequired {
                return Err(ControlError::Auth(
                    "enter the verification code before 2FA password".into(),
                ));
            }
            if phase != AuthPhase::PasswordRequired {
                let (_, p) = Self::wait_for_auth_transition(
                    &account,
                    Duration::from_secs(15),
                    AuthWait::AfterCode,
                    "not waiting for 2FA yet — try again in a moment",
                )
                .await?;
                if p != AuthPhase::PasswordRequired {
                    return Err(ControlError::Auth(format!(
                        "unexpected auth phase before 2FA ({p:?})"
                    )));
                }
            }
            account
                .submit_password(req.password.unwrap())
                .await
                .map_err(|e| ControlError::Auth(format!("2FA failed ({e})")))?;
            return self.resolve_http_after_password(&rec, account).await;
        }

        // Step: registration name
        if has_name {
            if phase != AuthPhase::RegistrationRequired {
                return Err(ControlError::Auth(format!(
                    "registration not required (phase={phase:?})"
                )));
            }
            account.register_user(req.first_name.unwrap(), None).await?;
            return self.resolve_http_after_register(&rec, account).await;
        }

        // Step: verification code — never call submit_phone here
        if has_code {
            let ready = match phase {
                AuthPhase::CodeRequired => true,
                AuthPhase::PasswordRequired => {
                    return Ok(Self::pending_login(
                        &rec,
                        AuthPhase::PasswordRequired,
                        "2FA password required",
                    ));
                }
                AuthPhase::RegistrationRequired => {
                    return Ok(Self::pending_login(
                        &rec,
                        AuthPhase::RegistrationRequired,
                        "registration first name required",
                    ));
                }
                AuthPhase::PhoneRequired => {
                    // Phone was sent on previous request; TDLib may still be catching up.
                    match Self::wait_for_auth_transition(
                        &account,
                        Duration::from_secs(15),
                        AuthWait::AfterPhone,
                        "SMS code prompt not ready yet — wait a few seconds and try the code again",
                    )
                    .await
                    {
                        Ok((_, AuthPhase::CodeRequired)) => true,
                        Ok((_, AuthPhase::PasswordRequired)) => {
                            return Ok(Self::pending_login(
                                &rec,
                                AuthPhase::PasswordRequired,
                                "2FA password required",
                            ));
                        }
                        Ok((_, p)) => {
                            return Err(ControlError::Auth(format!(
                                "cannot submit code (phase={p:?})"
                            )));
                        }
                        Err(e) => return Err(e),
                    }
                }
                other => {
                    return Err(ControlError::Auth(format!(
                        "cannot submit code (phase={other:?})"
                    )));
                }
            };
            let _ = ready;
            let code = req.code.unwrap().trim().to_string();
            eprintln!("gram login_http: submitting code for key={key}");
            account
                .submit_code(code)
                .await
                .map_err(|e| ControlError::Auth(format!("invalid authentication code ({e})")))?;
            return self.resolve_http_after_code(&rec, account).await;
        }

        // Step: phone number only
        match phase {
            AuthPhase::CodeRequired => {
                return Ok(Self::pending_login(
                    &rec,
                    AuthPhase::CodeRequired,
                    "Enter the code sent to your Telegram app",
                ));
            }
            AuthPhase::PasswordRequired => {
                return Ok(Self::pending_login(
                    &rec,
                    AuthPhase::PasswordRequired,
                    "2FA password required",
                ));
            }
            AuthPhase::RegistrationRequired => {
                return Ok(Self::pending_login(
                    &rec,
                    AuthPhase::RegistrationRequired,
                    "registration first name required",
                ));
            }
            AuthPhase::PhoneRequired => {}
            other => {
                return Err(ControlError::Auth(format!(
                    "cannot start login (phase={other:?})"
                )));
            }
        }

        eprintln!("gram login_http: submitting phone for key={key}");
        account.submit_phone(rec.phone.clone()).await?;
        // Prefer returning only when WaitCode is visible, but don't block the UI forever.
        match Self::wait_for_auth_transition(
            &account,
            Duration::from_secs(12),
            AuthWait::AfterPhone,
            "timed out waiting for authentication code prompt",
        )
        .await
        {
            Ok((status, p)) => {
                eprintln!("gram login_http: after phone status={status} phase={p:?}");
                if p == AuthPhase::PasswordRequired {
                    return Ok(Self::pending_login(
                        &rec,
                        AuthPhase::PasswordRequired,
                        "2FA password required",
                    ));
                }
            }
            Err(_) => {
                eprintln!(
                    "gram login_http: WaitCode not observed yet; returning CODE_REQUIRED anyway"
                );
            }
        }
        Ok(Self::pending_login(
            &rec,
            AuthPhase::CodeRequired,
            "Enter the code sent to your Telegram app",
        ))
    }

    async fn ensure_boot(account: &Account) -> Result<(), ControlError> {
        if matches!(
            account.auth_state().await,
            TelegramAccountStatus::Created | TelegramAccountStatus::Initializing
        ) {
            let _ = Self::wait_for_auth_transition(
                account,
                Duration::from_secs(60),
                AuthWait::Boot,
                "timed out waiting for TDLib auth state",
            )
            .await?;
        }
        Ok(())
    }

    async fn finish_authorized(
        &self,
        rec: &AccountRecord,
        account: &Account,
    ) -> Result<LoginResult, ControlError> {
        let mut rec = rec.clone();
        if let Ok(profile) = account.profile().await {
            rec.display_name = profile.display_name;
            rec.username = profile.username;
        }
        self.write_meta(&rec)?;
        let view = AccountView {
            key: rec.key.clone(),
            phone: rec.phone.clone(),
            status: "authorized".into(),
            display_name: rec.display_name.clone(),
            username: rec.username.clone(),
            data_dir: self.paths.account(&rec.key).display().to_string(),
        };
        self.live_remove(&rec.key);
        let _ = account.shutdown().await;
        Ok(LoginResult {
            key: rec.key,
            phase: AuthPhase::Authorized,
            message: "account authorized".into(),
            view: Some(view),
        })
    }

    fn live_get(&self, key: &str) -> Option<Arc<Account>> {
        self.live.lock().unwrap().get(key).cloned()
    }

    fn live_insert(&self, key: String, account: Arc<Account>) {
        self.live.lock().unwrap().insert(key, account);
    }

    fn live_remove(&self, key: &str) -> Option<Arc<Account>> {
        self.live.lock().unwrap().remove(key)
    }

    fn live_contains(&self, key: &str) -> bool {
        self.live.lock().unwrap().contains_key(key)
    }

    pub fn is_live(&self, key: &str) -> bool {
        self.live_contains(key)
    }

    fn wants_inline_code_step(req: &LoginRequest, prompts: &LoginPrompts<'_>) -> bool {
        req.code.as_ref().is_some_and(|c| !c.trim().is_empty())
            || matches!(prompts, LoginPrompts::Interactive { .. })
    }

    fn is_http_login(prompts: &LoginPrompts<'_>) -> bool {
        matches!(prompts, LoginPrompts::None)
    }

    async fn resolve_http_after_code(
        &self,
        rec: &AccountRecord,
        account: Arc<Account>,
    ) -> Result<LoginResult, ControlError> {
        // Poll briefly — UI must not hang. Prefer next step / success over long waits.
        let (_, phase) = Self::wait_for_auth_transition(
            &account,
            Duration::from_secs(20),
            AuthWait::AfterCode,
            "timed out after authentication code — check the code and try again",
        )
        .await?;
        match phase {
            AuthPhase::Authorized => self.finish_authorized(rec, &account).await,
            AuthPhase::PasswordRequired => Ok(Self::pending_login(
                rec,
                AuthPhase::PasswordRequired,
                "2FA password required",
            )),
            AuthPhase::RegistrationRequired => Ok(Self::pending_login(
                rec,
                AuthPhase::RegistrationRequired,
                "registration first name required",
            )),
            AuthPhase::CodeRequired => Err(ControlError::Auth(
                "invalid or expired authentication code".into(),
            )),
            other => {
                self.abort_login(&rec.key, account).await;
                Err(ControlError::Auth(format!(
                    "authentication incomplete (phase={other:?})"
                )))
            }
        }
    }

    async fn resolve_http_after_password(
        &self,
        rec: &AccountRecord,
        account: Arc<Account>,
    ) -> Result<LoginResult, ControlError> {
        let (_, phase) = Self::wait_for_auth_transition(
            &account,
            Duration::from_secs(25),
            AuthWait::AfterPassword,
            "timed out after 2FA password",
        )
        .await?;
        match phase {
            AuthPhase::Authorized => self.finish_authorized(rec, &account).await,
            AuthPhase::RegistrationRequired => Ok(Self::pending_login(
                rec,
                AuthPhase::RegistrationRequired,
                "registration first name required",
            )),
            AuthPhase::PasswordRequired => {
                Err(ControlError::Auth("invalid or expired 2FA password".into()))
            }
            other => {
                self.abort_login(&rec.key, account).await;
                Err(ControlError::Auth(format!(
                    "authentication incomplete (phase={other:?})"
                )))
            }
        }
    }

    async fn resolve_http_after_register(
        &self,
        rec: &AccountRecord,
        account: Arc<Account>,
    ) -> Result<LoginResult, ControlError> {
        let (_, phase) = Self::wait_for_auth_transition(
            &account,
            Duration::from_secs(25),
            AuthWait::AfterPassword,
            "timed out after registration",
        )
        .await?;
        match phase {
            AuthPhase::Authorized => self.finish_authorized(rec, &account).await,
            other => {
                self.abort_login(&rec.key, account).await;
                Err(ControlError::Auth(format!(
                    "authentication incomplete (phase={other:?})"
                )))
            }
        }
    }

    pub async fn status(&self, key: &str) -> Result<AccountView, ControlError> {
        let rec = self.load_record(key)?;
        if let Some(live) = self.live_get(&rec.key) {
            let status = live.auth_state().await;
            return Ok(AccountView {
                key: rec.key,
                phone: rec.phone,
                status: status.as_str().into(),
                display_name: rec.display_name,
                username: rec.username,
                data_dir: self.paths.account(key).display().to_string(),
            });
        }
        let account = self.open_account(&rec)?;
        match account.start().await {
            Ok(()) => {
                let status = account.auth_state().await;
                let _ = account.shutdown().await;
                Ok(AccountView {
                    key: rec.key,
                    phone: rec.phone,
                    status: status.as_str().into(),
                    display_name: rec.display_name,
                    username: rec.username,
                    data_dir: self.paths.account(key).display().to_string(),
                })
            }
            Err(e) => Ok(AccountView {
                key: rec.key,
                phone: rec.phone,
                status: format!("error: {e}"),
                display_name: rec.display_name,
                username: rec.username,
                data_dir: self.paths.account(key).display().to_string(),
            }),
        }
    }

    pub async fn start(&self, key: &str) -> Result<AccountView, ControlError> {
        let rec = self.load_record(key)?;
        let account = if let Some(live) = self.live_get(&rec.key) {
            live
        } else {
            let acc = Arc::new(self.open_account(&rec)?);
            acc.start().await?;
            self.live_insert(rec.key.clone(), acc.clone());
            acc
        };
        let status = account.auth_state().await;
        Ok(AccountView {
            key: rec.key,
            phone: rec.phone,
            status: status.as_str().into(),
            display_name: rec.display_name,
            username: rec.username,
            data_dir: self.paths.account(key).display().to_string(),
        })
    }

    pub async fn stop(&self, key: &str) -> Result<(), ControlError> {
        let key = sanitize_key(key);
        self.watches.stop(&key);
        if let Some(acc) = self.live_remove(&key) {
            let _ = acc.shutdown().await;
        }
        Ok(())
    }

    pub fn watch_start(
        &self,
        key: &str,
        chat_id: i64,
        keywords: Vec<String>,
    ) -> Result<WatchStatus, ControlError> {
        let key = sanitize_key(key);
        let account = self
            .live_get(&key)
            .ok_or_else(|| ControlError::Unavailable("account is not started — press Start first".into()))?;
        self.watches
            .start(key.clone(), account, chat_id, keywords)
            .map_err(ControlError::Invalid)?;
        Ok(self.watches.status(&key))
    }

    pub fn watch_stop(&self, key: &str) -> WatchStatus {
        let key = sanitize_key(key);
        self.watches.stop(&key);
        self.watches.status(&key)
    }

    pub fn watch_status(&self, key: &str) -> WatchStatus {
        self.watches.status(&sanitize_key(key))
    }

    pub fn watch_hits(&self, key: &str, limit: Option<u32>) -> Vec<WatchHit> {
        self.watches
            .hits(&sanitize_key(key), limit.unwrap_or(50) as usize)
    }

    pub async fn logout(&self, key: &str) -> Result<(), ControlError> {
        let rec = self.load_record(key)?;
        let _ = self.stop(&rec.key).await;
        let account = self.open_account(&rec)?;
        let _ = account.start().await;
        account.logout().await?;
        Ok(())
    }

    pub async fn remove(&self, key: &str) -> Result<(), ControlError> {
        let rec = self.load_record(key)?;
        let _ = self.stop(&rec.key).await;
        let dir = self.paths.account(&rec.key);
        fs::remove_dir_all(&dir).map_err(|e| ControlError::Io(e.to_string()))?;
        Ok(())
    }

    async fn with_ready_account<T, F, Fut>(&self, key: &str, f: F) -> Result<T, ControlError>
    where
        F: FnOnce(Arc<Account>) -> Fut,
        Fut: Future<Output = Result<T, ControlError>>,
    {
        let rec = self.load_record(key)?;
        let (account, ephemeral) = if let Some(a) = self.live_get(&rec.key) {
            (a, false)
        } else {
            let a = Arc::new(self.open_account(&rec)?);
            a.start().await?;
            let status = a.auth_state().await;
            if status != TelegramAccountStatus::Ready {
                let _ = a.shutdown().await;
                return Err(ControlError::Auth(format!(
                    "account not ready ({})",
                    status.as_str()
                )));
            }
            (a, true)
        };
        let result = f(account.clone()).await;
        if ephemeral {
            let _ = account.shutdown().await;
        }
        result
    }

    async fn resolve_chat_id(account: &Account, chat: &str) -> Result<i64, ControlError> {
        let chat = chat.trim();
        if let Ok(id) = chat.parse::<i64>() {
            return Ok(id);
        }
        let username = chat.trim_start_matches('@');
        let found = account.search_chats(username, Some(5)).await?;
        found
            .chats
            .into_iter()
            .find(|c| {
                c.username
                    .as_ref()
                    .map(|u| u.eq_ignore_ascii_case(username))
                    .unwrap_or(false)
            })
            .map(|c| c.id.0)
            .ok_or_else(|| ControlError::NotFound(format!("chat `{chat}` not found")))
    }

    pub async fn send(&self, key: &str, chat: &str, text: &str) -> Result<i64, ControlError> {
        let chat = chat.to_string();
        let text = text.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            let msg_id = account.send_message(chat_id, text).await?;
            Ok(msg_id.0)
        })
        .await
    }

    pub async fn edit_message(
        &self,
        key: &str,
        chat: &str,
        message_id: i64,
        text: &str,
    ) -> Result<(), ControlError> {
        let chat = chat.to_string();
        let text = text.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            account.edit_message(chat_id, message_id, text).await?;
            Ok(())
        })
        .await
    }

    pub async fn delete_messages(
        &self,
        key: &str,
        chat: &str,
        message_ids: Vec<i64>,
    ) -> Result<(), ControlError> {
        let chat = chat.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            account.delete_messages(chat_id, message_ids).await?;
            Ok(())
        })
        .await
    }

    pub async fn forward_messages(
        &self,
        key: &str,
        from_chat: &str,
        to_chat: &str,
        message_ids: Vec<i64>,
    ) -> Result<(), ControlError> {
        let from_chat = from_chat.to_string();
        let to_chat = to_chat.to_string();
        self.with_ready_account(key, move |account| async move {
            let from_chat_id = Self::resolve_chat_id(&account, &from_chat).await?;
            let to_chat_id = Self::resolve_chat_id(&account, &to_chat).await?;
            account
                .forward_messages(from_chat_id, to_chat_id, message_ids)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn send_photo(
        &self,
        key: &str,
        chat: &str,
        path: &str,
        caption: Option<String>,
    ) -> Result<i64, ControlError> {
        let chat = chat.to_string();
        let path = path.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            let msg_id = account.send_photo(chat_id, path, caption).await?;
            Ok(msg_id.0)
        })
        .await
    }

    pub async fn send_document(
        &self,
        key: &str,
        chat: &str,
        path: &str,
        caption: Option<String>,
    ) -> Result<i64, ControlError> {
        let chat = chat.to_string();
        let path = path.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            let msg_id = account.send_document(chat_id, path, caption).await?;
            Ok(msg_id.0)
        })
        .await
    }

    pub async fn list_chats(
        &self,
        key: &str,
        limit: Option<u32>,
    ) -> Result<ListChatsResponse, ControlError> {
        self.with_ready_account(key, move |account| async move {
            Ok(account.list_chats(limit).await?)
        })
        .await
    }

    pub async fn search_chats(
        &self,
        key: &str,
        query: &str,
        limit: Option<u32>,
    ) -> Result<ListChatsResponse, ControlError> {
        let query = query.to_string();
        self.with_ready_account(key, move |account| async move {
            Ok(account.search_chats(query, limit).await?)
        })
        .await
    }

    pub async fn get_chat(&self, key: &str, chat: &str) -> Result<TelegramChat, ControlError> {
        let chat = chat.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            Ok(account.get_chat(chat_id).await?)
        })
        .await
    }

    pub async fn get_messages(
        &self,
        key: &str,
        chat: &str,
        limit: Option<u32>,
    ) -> Result<Vec<TelegramMessage>, ControlError> {
        let chat = chat.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            Ok(account.get_messages(chat_id, limit).await?)
        })
        .await
    }

    pub async fn profile(&self, key: &str) -> Result<TelegramAccountProfile, ControlError> {
        self.with_ready_account(
            key,
            move |account| async move { Ok(account.profile().await?) },
        )
        .await
    }

    pub async fn join_public_chat(
        &self,
        key: &str,
        username: &str,
    ) -> Result<TelegramChat, ControlError> {
        let username = username.trim().trim_start_matches('@').to_string();
        self.with_ready_account(key, move |account| async move {
            Ok(account.join_public_chat(username).await?)
        })
        .await
    }

    pub async fn leave_chat(&self, key: &str, chat: &str) -> Result<(), ControlError> {
        let chat = chat.to_string();
        self.with_ready_account(key, move |account| async move {
            let chat_id = Self::resolve_chat_id(&account, &chat).await?;
            account.leave_chat(chat_id).await?;
            Ok(())
        })
        .await
    }

    pub async fn download_file(
        &self,
        key: &str,
        file_id: i32,
        priority: Option<i32>,
    ) -> Result<DownloadedFile, ControlError> {
        self.with_ready_account(key, move |account| async move {
            Ok(account.download_file(file_id, priority).await?)
        })
        .await
    }

    pub fn info(&self, key: &str) -> Result<AccountRecord, ControlError> {
        self.load_record(key)
    }
}
