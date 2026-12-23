//! Warnungen bei Missbrauchsverdacht: viele Auslandsanrufe oder viele vom
//! Missbrauchsschutz abgewiesene Anrufe pro Stunde.
//!
//! Alle 5 Minuten prüfen. Jede aktive Warnung kommt ins Log; ist ALERT_MAIL_TO
//! gesetzt, geht zusätzlich eine E-Mail über Microsoft Graph raus (beim Eintreten
//! und danach höchstens einmal pro Stunde, solange die Warnung anhält).

use std::{path::PathBuf, sync::Arc, time::Duration};

use serde_json::Value;

use crate::{cdr::CdrStore, graph::Graph, settings};

/// Höchstens eine E-Mail pro Art und Stunde
const MAIL_INTERVAL: i64 = 3600;

#[derive(Default)]
struct Sent {
    fraud: Option<i64>,
    abuse: Option<i64>,
}

pub fn spawn(cdr: Arc<CdrStore>, graph: Arc<Graph>, settings_file: PathBuf, fqdn: String) {
    tokio::spawn(async move {
        let mut sent = Sent::default();
        loop {
            let fraud = cdr.fraud_alert(&settings_file).await;
            let abuse = cdr.abuse_alert(&settings_file).await;
            if let Some(a) = &fraud {
                tracing::warn!(
                    "Missbrauchsverdacht: {} Anrufe ins Ausland in der letzten Stunde (Grenze {})",
                    a["count"],
                    a["limit"]
                );
            }
            if let Some(a) = &abuse {
                tracing::warn!(
                    "Missbrauchsverdacht: {} abgewiesene Anrufe in der letzten Stunde (Grenze {}), Gründe {}",
                    a["count"],
                    a["limit"],
                    a["kinds"]
                );
            }
            let eff = settings::effective(&settings_file);
            let to = eff
                .get("ALERT_MAIL_TO")
                .map(|(v, _)| v.clone())
                .unwrap_or_default();
            let from = eff
                .get("ALERT_MAIL_FROM")
                .map(|(v, _)| v.clone())
                .unwrap_or_default();
            let now = chrono::Utc::now().timestamp();
            if !to.trim().is_empty() && !from.trim().is_empty() {
                for (kind, alert, last) in [
                    ("fraud", &fraud, &mut sent.fraud),
                    ("abuse", &abuse, &mut sent.abuse),
                ] {
                    let Some(a) = alert else {
                        // Warnung vorbei: beim nächsten Mal sofort wieder melden
                        *last = None;
                        continue;
                    };
                    if last.is_some_and(|t| now - t < MAIL_INTERVAL) {
                        continue;
                    }
                    let (subject, body) = mail_text(kind, a, &fqdn);
                    match graph
                        .send_mail(&from, &recipients(&to), &subject, &body)
                        .await
                    {
                        Ok(()) => {
                            tracing::info!("Warnung per E-Mail verschickt ({kind})");
                            *last = Some(now);
                        }
                        Err(e) => tracing::warn!("Warnung per E-Mail: {e}"),
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

pub fn recipients(list: &str) -> Vec<String> {
    list.split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// Betreff und Text der E-Mail (bewusst nur Text, keine Links)
pub fn mail_text(kind: &str, a: &Value, fqdn: &str) -> (String, String) {
    let count = a["count"].as_u64().unwrap_or(0);
    let limit = a["limit"].as_u64().unwrap_or(0);
    if kind == "fraud" {
        return (
            format!("SBC {fqdn}: Missbrauchsverdacht – {count} Auslandsanrufe in einer Stunde"),
            format!(
                "Über den SBC {fqdn} gingen in der letzten Stunde {count} Anrufe ins Ausland (Warngrenze {limit}).\n\n\
                 Bitte den Verlauf in der Weboberfläche prüfen. Bei Verdacht das betroffene Teams-Konto sperren \
                 und die Anmeldungen in Entra ID kontrollieren.\n"
            ),
        );
    }
    let kinds = a["kinds"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| format!("  {}: {}", kind_text(k), v))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let top = a["top"]
        .as_array()
        .map(|l| {
            l.iter()
                .map(|e| {
                    format!(
                        "  {}: {}",
                        e["from"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("unbekannt"),
                        e["count"]
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    (
        format!("SBC {fqdn}: Missbrauchsverdacht – {count} abgewiesene Anrufe in einer Stunde"),
        format!(
            "Der Missbrauchsschutz des SBC {fqdn} hat in der letzten Stunde {count} Anrufe abgewiesen (Warngrenze {limit}).\n\n\
             Gründe:\n{kinds}\n\nHäufigste Absender:\n{top}\n\n\
             Viele abgewiesene Anrufe aus Teams deuten auf ein gekapertes Konto hin; viele unbekannte Ziele vom \
             Provider auf Abtastversuche aus dem Internet (erlaubte Provider-Netze prüfen).\n"
        ),
    )
}

fn kind_text(k: &str) -> &str {
    match k {
        "premium" => "Mehrwertnummer",
        "prefix" => "gesperrte Vorwahl",
        "country" => "Land nicht erlaubt",
        "limit_total" => "Grenze gleichzeitiger Gespräche (gesamt)",
        "limit_user" => "Grenze gleichzeitiger Gespräche (pro Benutzer)",
        "unknown_destination" => "unbekannte Zielnummer vom Provider",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_lists_reasons_and_sources() {
        let a = serde_json::json!({
            "count": 7, "limit": 5,
            "kinds": { "country": 6, "premium": 1 },
            "top": [{ "from": "+41445550161", "count": 6 }, { "from": "", "count": 1 }],
        });
        let (subject, body) = mail_text("abuse", &a, "sbc.example.ch");
        assert!(subject.contains("7 abgewiesene"));
        assert!(body.contains("Land nicht erlaubt: 6"));
        assert!(body.contains("+41445550161: 6"));
        assert!(body.contains("unbekannt: 1"));
        let (subject, _) = mail_text("fraud", &serde_json::json!({"count": 30, "limit": 20}), "x");
        assert!(subject.contains("30 Auslandsanrufe"));
    }

    #[test]
    fn splits_recipients() {
        assert_eq!(
            recipients("a@example.ch; b@example.ch,,"),
            vec!["a@example.ch", "b@example.ch"]
        );
    }
}
