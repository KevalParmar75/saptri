use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use saptri_core::{ApiProtocol, ProviderKind};
use saptri_providers::{ModelGateway, ProviderRegistry};
use saptri_vault::CredentialVault;
use secrecy::SecretString;
use std::io::{self, Write};
use tokio_util::sync::CancellationToken;

pub fn prompt_line(label: &str, default: Option<&str>) -> Result<String> {
    if let Some(def) = default {
        print!("{label} [{def}]: ");
    } else {
        print!("{label}: ");
    }
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    let trimmed = buf.trim().to_string();
    if trimmed.is_empty() {
        Ok(default.unwrap_or_default().to_string())
    } else {
        Ok(trimmed)
    }
}

pub fn prompt_secret(label: &str) -> Result<String> {
    print!("{label}: ");
    io::stdout().flush()?;

    if enable_raw_mode().is_err() {
        let mut buf = String::new();
        io::stdin().read_line(&mut buf)?;
        println!();
        return Ok(buf.trim().to_string());
    }

    let _ = execute!(io::stdout(), EnableBracketedPaste);
    // Drain any leftover key-release events from the previous stdin::read_line()
    while event::poll(std::time::Duration::from_millis(10)).unwrap_or(false) {
        let _ = event::read();
    }

    let mut secret = String::new();
    let res = loop {
        match event::read() {
            Ok(Event::Paste(pasted)) => {
                let clean: String = pasted
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect();
                for _ in 0..clean.chars().count() {
                    print!("*");
                }
                let _ = io::stdout().flush();
                secret.push_str(&clean);
            }
            Ok(Event::Key(KeyEvent {
                code,
                kind,
                modifiers,
                ..
            })) => {
                if kind != KeyEventKind::Press {
                    continue;
                }
                if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('c')) {
                    println!();
                    break Ok(String::new());
                }
                if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('v')) {
                    if let Some(clip) = read_clipboard_text() {
                        let clean: String = clip.chars().filter(|c| !c.is_control()).collect();
                        for _ in 0..clean.chars().count() {
                            print!("*");
                        }
                        let _ = io::stdout().flush();
                        secret.push_str(&clean);
                    }
                    continue;
                }
                match code {
                    KeyCode::Enter => {
                        println!();
                        break Ok(secret);
                    }
                    KeyCode::Backspace => {
                        if secret.pop().is_some() {
                            print!("\x08 \x08");
                            let _ = io::stdout().flush();
                        }
                    }
                    KeyCode::Esc => {
                        println!();
                        break Ok(String::new());
                    }
                    KeyCode::Char(c) if !modifiers.contains(KeyModifiers::CONTROL) => {
                        secret.push(c);
                        print!("*");
                        let _ = io::stdout().flush();
                    }
                    _ => {}
                }
            }
            Ok(_) => {}
            Err(e) => break Err(anyhow::anyhow!(e)),
        }
    };
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    let _ = disable_raw_mode();
    res
}

#[cfg(windows)]
fn read_clipboard_text() -> Option<String> {
    clipboard_win::get_clipboard_string().ok()
}

#[cfg(not(windows))]
fn read_clipboard_text() -> Option<String> {
    None
}

pub(crate) fn read_clipboard_text_opt() -> Option<String> {
    read_clipboard_text()
}

pub(crate) fn write_clipboard_text_opt(text: &str) -> bool {
    #[cfg(windows)]
    {
        clipboard_win::set_clipboard_string(text).is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        false
    }
}

pub async fn run_connect_wizard(
    registry: &mut ProviderRegistry,
    vault: &CredentialVault,
    gateway: &ModelGateway,
    preselected_kind: Option<ProviderKind>,
) -> Result<Option<(String, Option<String>)>> {
    println!("\n=== Connect Model Provider (BYOK) ===");
    let kinds = ProviderKind::all();
    let kind = if let Some(k) = preselected_kind {
        k
    } else {
        for (idx, k) in kinds.iter().enumerate() {
            println!("  {:2}. {} ({})", idx + 1, k.display_name(), k.id_str());
        }
        let raw = prompt_line("Select provider number or name", Some("1"))?;
        if let Ok(num) = raw.parse::<usize>() {
            if num >= 1 && num <= kinds.len() {
                kinds[num - 1]
            } else {
                println!("Invalid selection.");
                return Ok(None);
            }
        } else if let Some(k) = ProviderKind::from_str_loose(&raw) {
            k
        } else {
            println!("Unknown provider '{raw}'.");
            return Ok(None);
        }
    };

    let default_id = kind.id_str().to_string();
    let provider_id = prompt_line("Provider profile ID", Some(&default_id))?
        .to_ascii_lowercase();

    let protocols = ApiProtocol::all();
    let default_proto = kind.default_protocol();
    println!("Available API protocols:");
    let mut default_proto_idx = 1usize;
    for (i, p) in protocols.iter().enumerate() {
        if *p == default_proto {
            default_proto_idx = i + 1;
        }
        println!("  {}. {}", i + 1, p.label());
    }
    let proto_raw = prompt_line("Select protocol", Some(&default_proto_idx.to_string()))?;
    let protocol = if let Ok(num) = proto_raw.parse::<usize>() {
        protocols.get(num.saturating_sub(1)).copied().unwrap_or(default_proto)
    } else {
        ApiProtocol::from_str_loose(&proto_raw).unwrap_or(default_proto)
    };

    let base_url = prompt_line("Base URL", Some(kind.default_base_url()))?;
    let env_var = prompt_line(
        "Fallback env var (optional)",
        Some(kind.default_env_var()),
    )?;

    let mut cfg = registry.add_or_update_provider(
        &provider_id,
        kind,
        Some(protocol),
        Some(base_url),
        Some(kind.display_name().to_string()),
        Some(env_var),
    )?;

    if kind.requires_api_key() {
        let key_raw = prompt_secret("Enter API key (hidden, encrypted at rest)")?;
        if !key_raw.is_empty() {
            let secret = SecretString::from(key_raw);
            vault.set_credential(&cfg.id, &secret)?;
            println!("Encrypted and saved API key for '{}'.", cfg.id);
        } else {
            println!("No key entered; will rely on existing vault entry or env var if present.");
        }
    } else {
        let key_raw = prompt_secret("Optional API key (press Enter to skip for local endpoint)")?;
        if !key_raw.is_empty() {
            vault.set_credential(&cfg.id, &SecretString::from(key_raw))?;
        }
    }

    let test_now = prompt_line("Test credentials and discover models now? (y/n)", Some("y"))?;
    let mut selected_model = cfg.default_model.clone();

    if test_now.eq_ignore_ascii_case("y") || test_now.eq_ignore_ascii_case("yes") {
        print!("Testing '{}'...", cfg.id);
        let _ = io::stdout().flush();
        let cancel = CancellationToken::new();
        match gateway.test_provider(&cfg, vault, None, cancel.clone()).await {
            Ok(msg) => {
                println!(" OK: {msg}");
                match gateway.discover_models(&cfg, vault, cancel).await {
                    Ok(models) if !models.is_empty() => {
                        let merged = registry.merge_discovered_models(&cfg.id, models)?;
                        let preview_count = merged.len().min(20);
                        println!("Discovered {} models (showing first {preview_count}):", merged.len());
                        for (i, m) in merged.iter().take(preview_count).enumerate() {
                            println!("  {:2}. {}", i + 1, m.id);
                        }
                        let choice = prompt_line(
                            "Select default model number or type a model ID",
                            merged.first().map(|m| m.id.as_str()),
                        )?;
                        let chosen = if let Ok(idx) = choice.parse::<usize>() {
                            merged
                                .get(idx.saturating_sub(1))
                                .map(|m| m.id.clone())
                                .unwrap_or(choice)
                        } else {
                            choice
                        };
                        if !chosen.is_empty() {
                            registry.set_default_model(&cfg.id, &chosen)?;
                            selected_model = Some(chosen);
                        }
                    }
                    Ok(_) => {
                        println!("No models returned by endpoint.");
                    }
                    Err(e) => {
                        println!("Model discovery failed: {e}");
                    }
                }
            }
            Err(e) => {
                println!(" FAILED: {e}");
            }
        }
    }

    if selected_model.is_none() {
        let manual = prompt_line("Enter a model ID manually (or leave blank)", None)?;
        if !manual.is_empty() {
            registry.add_manual_model(&cfg.id, &manual, None, None)?;
            registry.set_default_model(&cfg.id, &manual)?;
            selected_model = Some(manual);
        }
    }

    cfg = registry.get_provider(&cfg.id).cloned().unwrap_or(cfg);
    println!(
        "Provider '{}' ready (default model: {}).\n",
        cfg.id,
        selected_model.as_deref().unwrap_or("<none>")
    );
    Ok(Some((cfg.id, selected_model)))
}
