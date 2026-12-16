//! CLI command tree (clap). Thin layer over `control` + `server`.

use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::process::{Command, ExitCode as StdExit, Stdio};
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};

use crate::control::{BotService, ControlError, ExitCode, GramConfig, GramPaths};

#[cfg(feature = "accounts")]
use crate::control::{AccountService, LoginRequest};

#[derive(Debug, Parser)]
#[command(
    name = "gram",
    version,
    about = "Control plane for gram_api (bots + optional accounts)"
)]
pub struct Cli {
    /// Data directory (default: ~/.gram)
    #[arg(long, global = true, env = "GRAM_DATA_DIR")]
    pub data: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Telegram User Accounts (requires `--features accounts`)
    Acc {
        #[command(subcommand)]
        cmd: AccCmd,
    },
    /// Telegram Bots (Bot API)
    Bot {
        #[command(subcommand)]
        cmd: BotCmd,
    },
    /// Start local services
    Start {
        #[command(subcommand)]
        cmd: StartCmd,
    },
    /// Stop local services
    Stop {
        #[command(subcommand)]
        cmd: StopCmd,
    },
    /// Summary status
    Status,
    /// Version info
    Version,
}

#[derive(Debug, Subcommand)]
pub enum AccCmd {
    List,
    Login {
        /// Phone number (+7…)
        phone: Option<String>,
        #[arg(long = "phone")]
        phone_opt: Option<String>,
        /// Auth code (sensitive; prefer interactive prompt)
        #[arg(long)]
        code: Option<String>,
    },
    Logout {
        account: String,
    },
    Start {
        account: String,
    },
    Stop {
        account: String,
    },
    Status {
        account: String,
    },
    Info {
        account: String,
    },
    Remove {
        account: String,
    },
    Send {
        account: String,
        chat: String,
        message: String,
    },
    Chats {
        account: String,
        #[arg(long)]
        limit: Option<u32>,
    },
    Search {
        account: String,
        query: String,
        #[arg(long)]
        limit: Option<u32>,
    },
    Profile {
        account: String,
    },
    Edit {
        account: String,
        chat: String,
        message_id: i64,
        text: String,
    },
    Delete {
        account: String,
        chat: String,
        #[arg(num_args = 1..)]
        message_ids: Vec<i64>,
    },
    Forward {
        account: String,
        from: String,
        to: String,
        #[arg(num_args = 1..)]
        message_ids: Vec<i64>,
    },
    Photo {
        account: String,
        chat: String,
        path: String,
        #[arg(long)]
        caption: Option<String>,
    },
    Document {
        account: String,
        chat: String,
        path: String,
        #[arg(long)]
        caption: Option<String>,
    },
    Join {
        account: String,
        username: String,
    },
    Leave {
        account: String,
        chat: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum BotCmd {
    List,
    Add {
        name: Option<String>,
        #[arg(long = "name")]
        name_opt: Option<String>,
    },
    Remove {
        name: String,
    },
    Start {
        name: String,
    },
    Stop {
        name: String,
    },
    Status {
        name: String,
    },
    /// Call any Bot API method with optional JSON params
    Call {
        name: String,
        method: String,
        params: Option<String>,
    },
    Send {
        name: String,
        chat: String,
        message: String,
    },
    Me {
        name: String,
    },
    GetChat {
        name: String,
        chat_id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum StartCmd {
    /// Local Web UI (127.0.0.1 by default)
    Ui {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        port: Option<u16>,
        /// Run in the background (pid/log under ~/.gram)
        #[arg(short = 'd', long)]
        background: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum StopCmd {
    /// Stop the background Web UI
    Ui,
}

pub async fn run() -> StdExit {
    let cli = Cli::parse();
    match run_inner(cli).await {
        Ok(()) => StdExit::from(ExitCode::Success as u8),
        Err(e) => {
            eprintln!("Error: {e}");
            StdExit::from(ExitCode::from_error(&e) as u8)
        }
    }
}

async fn run_inner(cli: Cli) -> Result<(), ControlError> {
    let root = GramConfig::resolve_data_dir(cli.data.clone());
    let paths = GramPaths::new(root);
    paths.ensure()?;
    let mut config = GramConfig::load(&paths)?;

    #[cfg(feature = "embedded-telegram")]
    {
        // Allow stopping a leftover UI even after the build expired.
        let allow_without_keys = matches!(cli.command, Commands::Stop { .. });
        if !allow_without_keys {
            crate::expiry::ensure_not_expired()
                .await
                .map_err(|e| ControlError::Unavailable(e.to_string()))?;
            config.telegram.api_id = Some(crate::embedded::api_id());
            config.telegram.api_hash = Some(crate::embedded::api_hash());
        }
    }

    match cli.command {
        Commands::Version => {
            println!("gram {}", env!("CARGO_PKG_VERSION"));
            println!("gram_api {}", env!("CARGO_PKG_VERSION"));
            println!(
                "accounts {}",
                if cfg!(feature = "accounts") {
                    "enabled (TDLib linked)"
                } else {
                    "disabled (rebuild with --features accounts)"
                }
            );
            #[cfg(feature = "embedded-telegram")]
            {
                println!(
                    "embedded telegram yes (time_live {}s)",
                    crate::embedded::time_live_secs()
                );
            }
            Ok(())
        }
        Commands::Status => cmd_status(&paths, &config).await,
        Commands::Bot { cmd } => {
            let bots = BotService::new(paths.clone(), config.clone())?;
            cmd_bot(cmd, &bots).await
        }
        Commands::Start { cmd } => cmd_start(cmd, paths, &mut config).await,
        Commands::Stop { cmd } => cmd_stop(cmd, &paths),
        Commands::Acc { cmd } => {
            #[cfg(feature = "accounts")]
            {
                let accounts = AccountService::new(paths.clone(), config.clone())?;
                cmd_acc(cmd, &accounts).await
            }
            #[cfg(not(feature = "accounts"))]
            {
                let _ = cmd;
                Err(ControlError::Unavailable(
                    "`gram acc` requires a build with --features accounts (TDLib)".into(),
                ))
            }
        }
    }
}

async fn cmd_status(paths: &GramPaths, config: &GramConfig) -> Result<(), ControlError> {
    let bots = BotService::new(paths.clone(), config.clone())?;
    let bot_list = bots.list()?;
    let running = bot_list.iter().filter(|b| b.desired_running).count();
    println!("Gram");
    println!("Data        {}", paths.root().display());
    println!("Bots        {}", bot_list.len());
    println!("  Running   {running}");
    println!("  Stopped   {}", bot_list.len() - running);
    #[cfg(feature = "accounts")]
    {
        let accounts = AccountService::new(paths.clone(), config.clone())?;
        let list = accounts.list()?;
        println!("Accounts    {}", list.len());
    }
    #[cfg(not(feature = "accounts"))]
    {
        println!("Accounts    (feature disabled)");
    }
    match ui_running_pid(paths) {
        Some(pid) => println!("UI          running (pid {pid}; stop: gram stop ui)"),
        None => println!("UI          stopped (use: gram start ui [--background])"),
    }
    Ok(())
}

async fn cmd_bot(cmd: BotCmd, bots: &BotService) -> Result<(), ControlError> {
    match cmd {
        BotCmd::List => {
            let list = bots.list()?;
            if list.is_empty() {
                println!("No bots. Add one with: gram bot add");
                return Ok(());
            }
            println!("{:<16} {:<16} RUNNING", "NAME", "USERNAME");
            for b in list {
                println!(
                    "{:<16} {:<16} {}",
                    b.name,
                    b.username.as_deref().unwrap_or("-"),
                    if b.desired_running { "yes" } else { "no" }
                );
            }
            Ok(())
        }
        BotCmd::Add { name, name_opt } => {
            let name = name_opt
                .or(name)
                .ok_or_else(|| ControlError::Invalid("usage: gram bot add <name>".into()))?;
            eprint!("Bot token: ");
            let token = rpassword::read_password()
                .map_err(|e| ControlError::Io(e.to_string()))?
                .trim()
                .to_string();
            let rec = bots.add(&name, &token)?;
            println!("✓ Bot added: {}", rec.name);
            Ok(())
        }
        BotCmd::Remove { name } => {
            bots.remove(&name)?;
            println!("✓ Removed bot `{name}`");
            Ok(())
        }
        BotCmd::Start { name } => {
            let st = bots.start(&name).await?;
            println!(
                "✓ Bot `{}` verified (reachable={:?})",
                st.name, st.reachable
            );
            Ok(())
        }
        BotCmd::Stop { name } => {
            bots.stop(&name).await?;
            println!("✓ Bot `{name}` marked stopped");
            Ok(())
        }
        BotCmd::Status { name } => {
            let st = bots.status(&name).await?;
            println!("Bot: {}", st.name);
            println!("Username     {}", st.username.as_deref().unwrap_or("-"));
            println!("Running      {}", st.desired_running);
            println!("Token        {}", st.token_masked);
            println!("Reachable    {:?}", st.reachable);
            Ok(())
        }
        BotCmd::Call {
            name,
            method,
            params,
        } => {
            let params = parse_json_params(params.as_deref())?;
            let result = bots.call(&name, &method, params).await?;
            println!("{}", pretty_json(&result)?);
            Ok(())
        }
        BotCmd::Send {
            name,
            chat,
            message,
        } => {
            let chat_id = chat_id_value(&chat);
            let result = bots
                .send_message(
                    &name,
                    serde_json::json!({ "chat_id": chat_id, "text": message }),
                )
                .await?;
            println!("{}", pretty_json(&result)?);
            Ok(())
        }
        BotCmd::Me { name } => {
            let result = bots.get_me(&name).await?;
            println!("{}", pretty_json(&result)?);
            Ok(())
        }
        BotCmd::GetChat { name, chat_id } => {
            let result = bots.get_chat(&name, chat_id_value(&chat_id)).await?;
            println!("{}", pretty_json(&result)?);
            Ok(())
        }
    }
}

async fn cmd_start(
    cmd: StartCmd,
    paths: GramPaths,
    config: &mut GramConfig,
) -> Result<(), ControlError> {
    match cmd {
        StartCmd::Ui {
            host,
            port,
            background,
        } => {
            if background {
                return spawn_ui_background(&paths, config, host, port);
            }
            if let Some(h) = host {
                config.ui.host = h;
            }
            if let Some(p) = port {
                config.ui.port = p;
            }
            // Force localhost unless explicitly overridden already in config/CLI.
            if config.ui.host == "0.0.0.0" {
                eprintln!("Warning: binding 0.0.0.0 exposes UI on all interfaces");
            }
            let bots = BotService::new(paths.clone(), config.clone())?;
            #[cfg(feature = "accounts")]
            let accounts = AccountService::new(paths.clone(), config.clone())?;
            let state = Arc::new(crate::server::AppState {
                paths: paths.clone(),
                config: config.clone(),
                bots,
                #[cfg(feature = "accounts")]
                accounts,
            });
            let url = format!("http://{}:{}", config.ui.host, config.ui.port);
            println!("Gram UI");
            println!("Server: {url}");
            println!("✓ API started");
            println!("✓ Web UI started");
            println!("Open {url}");
            #[cfg(feature = "embedded-telegram")]
            crate::expiry::spawn_recheck_task();
            crate::server::serve(state, &config.ui.host, config.ui.port).await
        }
    }
}

fn cmd_stop(cmd: StopCmd, paths: &GramPaths) -> Result<(), ControlError> {
    match cmd {
        StopCmd::Ui => stop_ui_background(paths),
    }
}

fn spawn_ui_background(
    paths: &GramPaths,
    config: &GramConfig,
    host: Option<String>,
    port: Option<u16>,
) -> Result<(), ControlError> {
    if let Some(pid) = ui_running_pid(paths) {
        return Err(ControlError::Invalid(format!(
            "gram UI already running (pid {pid})"
        )));
    }

    let host = host.unwrap_or_else(|| config.ui.host.clone());
    let port = port.unwrap_or(config.ui.port);
    if host == "0.0.0.0" {
        eprintln!("Warning: binding 0.0.0.0 exposes UI on all interfaces");
    }

    paths.ensure()?;
    let log_path = paths.ui_log_file();
    let pid_path = paths.ui_pid_file();
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| ControlError::Io(e.to_string()))?;
    let log_err = log
        .try_clone()
        .map_err(|e| ControlError::Io(e.to_string()))?;

    let exe = std::env::current_exe().map_err(|e| ControlError::Io(e.to_string()))?;
    let args = vec![
        "start".to_string(),
        "ui".to_string(),
        "--host".to_string(),
        host.clone(),
        "--port".to_string(),
        port.to_string(),
        "--data".to_string(),
        paths.root().display().to_string(),
    ];

    let child = spawn_detached(&exe, &args, log, log_err)?;
    let pid = child.id();
    fs::write(&pid_path, format!("{pid}\n")).map_err(|e| ControlError::Io(e.to_string()))?;

    std::thread::sleep(Duration::from_millis(400));
    if !process_alive(pid) {
        let _ = fs::remove_file(&pid_path);
        return Err(ControlError::Io(format!(
            "UI process exited immediately; see {}",
            log_path.display()
        )));
    }

    let url = format!("http://{host}:{port}");
    println!("started {url}  (pid {pid})");
    println!("docs    {url}/docs");
    println!("log     {}", log_path.display());
    Ok(())
}

fn stop_ui_background(paths: &GramPaths) -> Result<(), ControlError> {
    let pid_path = paths.ui_pid_file();
    let Some(pid) = read_pid_file(&pid_path) else {
        return Err(ControlError::NotFound("gram UI is not running".into()));
    };
    if process_alive(pid) {
        kill_pid(pid)?;
        for _ in 0..20 {
            if !process_alive(pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if process_alive(pid) {
            return Err(ControlError::Io(format!("failed to stop pid {pid}")));
        }
    }
    let _ = fs::remove_file(&pid_path);
    println!("stopped");
    Ok(())
}

fn spawn_detached(
    exe: &std::path::Path,
    args: &[String],
    stdout: fs::File,
    stderr: fs::File,
) -> Result<std::process::Child, ControlError> {
    let mut cmd = if cfg!(unix) {
        let mut c = Command::new("nohup");
        c.arg(exe);
        c.args(args);
        c
    } else {
        let mut c = Command::new(exe);
        c.args(args);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().map_err(|e| ControlError::Io(e.to_string()))
}

fn ui_running_pid(paths: &GramPaths) -> Option<u32> {
    let pid_path = paths.ui_pid_file();
    let pid = read_pid_file(&pid_path)?;
    if process_alive(pid) {
        Some(pid)
    } else {
        let _ = fs::remove_file(pid_path);
        None
    }
}

fn read_pid_file(path: &std::path::Path) -> Option<u32> {
    fs::read_to_string(path)
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn kill_pid(pid: u32) -> Result<(), ControlError> {
    let status = Command::new("kill")
        .arg(pid.to_string())
        .status()
        .map_err(|e| ControlError::Io(e.to_string()))?;
    if !status.success() {
        return Err(ControlError::Io(format!("failed to stop pid {pid}")));
    }
    Ok(())
}

#[cfg(feature = "accounts")]
async fn cmd_acc(cmd: AccCmd, accounts: &AccountService) -> Result<(), ControlError> {
    match cmd {
        AccCmd::List => {
            let list = accounts.list()?;
            if list.is_empty() {
                println!("No accounts. Login with: gram acc login +7…");
                return Ok(());
            }
            println!("{:<16} {:<16} NAME", "ID", "PHONE");
            for a in list {
                println!(
                    "{:<16} {:<16} {}",
                    a.key,
                    a.phone,
                    a.display_name.as_deref().unwrap_or("-")
                );
            }
            Ok(())
        }
        AccCmd::Login {
            phone,
            phone_opt,
            code,
        } => {
            let phone = phone_opt
                .or(phone)
                .ok_or_else(|| ControlError::Invalid("usage: gram acc login <phone>".into()))?;
            println!("Telegram account login");
            println!("Phone: {phone}");
            let req = LoginRequest {
                phone,
                code,
                password: None,
                first_name: None,
            };
            let mut prompt_code = || {
                eprint!("Code: ");
                let mut line = String::new();
                std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| ControlError::Io(e.to_string()))?;
                Ok(line.trim().to_string())
            };
            let mut prompt_password = || {
                eprint!("2FA password: ");
                rpassword::read_password().map_err(|e| ControlError::Io(e.to_string()))
            };
            let mut prompt_name = || {
                eprint!("First name: ");
                let mut line = String::new();
                std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| ControlError::Io(e.to_string()))?;
                Ok(line.trim().to_string())
            };
            let res = accounts
                .login(
                    req,
                    crate::control::LoginPrompts::Interactive {
                        code: &mut prompt_code,
                        password: &mut prompt_password,
                        first_name: &mut prompt_name,
                    },
                )
                .await?;
            match res.phase {
                crate::control::AuthPhase::Authorized => {
                    println!("✓ Account authorized");
                    if let Some(v) = res.view {
                        println!("✓ Account: {}", v.phone);
                        println!("✓ Data: {}", v.data_dir);
                    }
                }
                other => {
                    println!("Phase: {other:?}");
                    println!("{}", res.message);
                }
            }
            Ok(())
        }
        AccCmd::Logout { account } => {
            accounts.logout(&account).await?;
            println!("✓ Logged out `{account}`");
            Ok(())
        }
        AccCmd::Start { account } => {
            let v = accounts.start(&account).await?;
            println!("✓ Started `{}` ({})", v.key, v.status);
            Ok(())
        }
        AccCmd::Stop { account } => {
            accounts.stop(&account).await?;
            println!("✓ Stopped `{account}`");
            Ok(())
        }
        AccCmd::Status { account } => {
            let v = accounts.status(&account).await?;
            println!("Account: {}", v.key);
            println!("Phone        {}", v.phone);
            println!("Status       {}", v.status);
            println!("Name         {}", v.display_name.as_deref().unwrap_or("-"));
            println!("Data         {}", v.data_dir);
            Ok(())
        }
        AccCmd::Info { account } => {
            let rec = accounts.info(&account)?;
            println!("{rec:#?}");
            Ok(())
        }
        AccCmd::Remove { account } => {
            accounts.remove(&account).await?;
            println!("✓ Removed `{account}`");
            Ok(())
        }
        AccCmd::Send {
            account,
            chat,
            message,
        } => {
            let id = accounts.send(&account, &chat, &message).await?;
            println!("✓ Sent message id={id}");
            Ok(())
        }
        AccCmd::Chats { account, limit } => {
            let chats = accounts.list_chats(&account, limit).await?;
            println!("{}", pretty_json(&serde_json::to_value(&chats)?)?);
            Ok(())
        }
        AccCmd::Search {
            account,
            query,
            limit,
        } => {
            let chats = accounts.search_chats(&account, &query, limit).await?;
            println!("{}", pretty_json(&serde_json::to_value(&chats)?)?);
            Ok(())
        }
        AccCmd::Profile { account } => {
            let profile = accounts.profile(&account).await?;
            println!("{}", pretty_json(&serde_json::to_value(&profile)?)?);
            Ok(())
        }
        AccCmd::Edit {
            account,
            chat,
            message_id,
            text,
        } => {
            accounts
                .edit_message(&account, &chat, message_id, &text)
                .await?;
            println!("✓ Edited message {message_id}");
            Ok(())
        }
        AccCmd::Delete {
            account,
            chat,
            message_ids,
        } => {
            accounts
                .delete_messages(&account, &chat, message_ids)
                .await?;
            println!("✓ Deleted messages");
            Ok(())
        }
        AccCmd::Forward {
            account,
            from,
            to,
            message_ids,
        } => {
            accounts
                .forward_messages(&account, &from, &to, message_ids)
                .await?;
            println!("✓ Forwarded messages");
            Ok(())
        }
        AccCmd::Photo {
            account,
            chat,
            path,
            caption,
        } => {
            let id = accounts.send_photo(&account, &chat, &path, caption).await?;
            println!("✓ Sent photo id={id}");
            Ok(())
        }
        AccCmd::Document {
            account,
            chat,
            path,
            caption,
        } => {
            let id = accounts
                .send_document(&account, &chat, &path, caption)
                .await?;
            println!("✓ Sent document id={id}");
            Ok(())
        }
        AccCmd::Join { account, username } => {
            let chat = accounts.join_public_chat(&account, &username).await?;
            println!("{}", pretty_json(&serde_json::to_value(&chat)?)?);
            Ok(())
        }
        AccCmd::Leave { account, chat } => {
            accounts.leave_chat(&account, &chat).await?;
            println!("✓ Left `{chat}`");
            Ok(())
        }
    }
}

fn parse_json_params(raw: Option<&str>) -> Result<serde_json::Value, ControlError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(serde_json::json!({})),
        Some(s) => serde_json::from_str(s).map_err(|e| ControlError::Invalid(e.to_string())),
    }
}

fn chat_id_value(chat: &str) -> serde_json::Value {
    if let Ok(id) = chat.parse::<i64>() {
        serde_json::json!(id)
    } else {
        serde_json::json!(chat)
    }
}

fn pretty_json(value: &serde_json::Value) -> Result<String, ControlError> {
    serde_json::to_string_pretty(value).map_err(|e| ControlError::Invalid(e.to_string()))
}
