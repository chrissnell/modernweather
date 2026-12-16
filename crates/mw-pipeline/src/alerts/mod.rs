//! Alert rows as the weather page reads them: the level, a readable name, the labelled
//! sections, a plain summary and the issuing office. Pure functions, no I/O.

use chrono::{DateTime, SecondsFormat, Utc};
use mw_component::Alert;
use serde::Serialize;

use self::text::{Level, Sections};

/// Stored Aeris alert text, read for the weather page: level, name, sections, office.
pub mod text;

/// The response body.
#[derive(Debug, Serialize)]
pub struct AlertsBody {
    pub alerts: Vec<AlertDto>,
}

/// One alert as the page reads it. Timestamps are RFC 3339 UTC or `null`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[schema(as = Alert)]
pub struct AlertDto {
    pub id: String,
    pub level: Level,
    pub name: String,
    #[schema(value_type = Option<chrono::DateTime<chrono::Utc>>)]
    pub begins_at: Option<String>,
    #[schema(value_type = Option<chrono::DateTime<chrono::Utc>>)]
    pub expires_at: Option<String>,
    #[schema(value_type = Option<chrono::DateTime<chrono::Utc>>)]
    pub issued_at: Option<String>,
    pub office: Option<String>,
    pub sections: Sections,
    pub summary: String,
    pub full_text: String,
}

/// Drops rows with no showable level and sorts warning, watch, advisory, statement.
///
/// The sort is stable, so within a level the store's order -- begins soonest, then ends
/// soonest -- is kept.
pub fn to_dtos(rows: Vec<Alert>) -> Vec<AlertDto> {
    let mut out: Vec<AlertDto> = rows.into_iter().filter_map(dto).collect();
    out.sort_by_key(|a| a.level);
    out
}

fn dto(row: Alert) -> Option<AlertDto> {
    let code = text::type_code(&row.data);
    let Some(level) = code.as_deref().and_then(text::level_of) else {
        tracing::debug!(
            alert = %row.alert_id,
            code = ?code,
            "an alert with no showable type code is left off /api/alerts"
        );
        return None;
    };
    if let Some(action) = code
        .as_deref()
        .and_then(|c| text::vtec_action(&row.body_full, c))
        .filter(|a| text::ends_the_alert(a))
    {
        tracing::debug!(
            alert = %row.alert_id,
            action,
            "an alert whose product ends it is left off /api/alerts"
        );
        return None;
    }
    // `body` is the product without its header; an upstream that sent none still has the
    // full text.
    let text = if row.body.trim().is_empty() {
        row.body_full.as_str()
    } else {
        row.body.as_str()
    };
    let sections = text::sections(text);
    let summary = text::summary(text);
    let office = text::office(&row.body_full);
    Some(AlertDto {
        level,
        name: text::title_case(&row.name),
        begins_at: row.begins_at.map(rfc3339),
        expires_at: row.expires_at.map(rfc3339),
        issued_at: row.issued_at.map(rfc3339),
        office,
        sections,
        summary,
        full_text: row.body_full,
        id: row.alert_id,
    })
}

fn rfc3339(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, code: Option<&str>) -> Alert {
        let details = match code {
            Some(c) => format!(r#"{{"type":"{c}"}}"#),
            None => "{}".to_string(),
        };
        Alert {
            alert_id: id.into(),
            issued_at: None,
            begins_at: None,
            expires_at: None,
            name: "WINTER STORM WARNING".into(),
            color: String::new(),
            body: "* WHAT...Snow.".into(),
            body_full: "URGENT\nNational Weather Service Boulder CO\n".into(),
            data: format!(r#"{{"id":"{id}","details":{details}}}"#),
        }
    }

    #[test]
    fn rows_sort_by_level_and_keep_the_store_order_within_one() {
        let ids: Vec<String> = to_dtos(vec![
            row("statement", Some("SPS")),
            row("advisory-1", Some("WI.Y")),
            row("warning", Some("WS.W")),
            row("advisory-2", Some("WW.Y")),
            row("watch", Some("FL.A")),
        ])
        .into_iter()
        .map(|a| a.id)
        .collect();
        assert_eq!(
            ids,
            ["warning", "watch", "advisory-1", "advisory-2", "statement"]
        );
    }

    #[test]
    fn a_row_without_a_showable_code_is_dropped() {
        let ids: Vec<String> = to_dtos(vec![
            row("no-code", None),
            row("outlook", Some("HWO")),
            row("kept", Some("WS.W")),
        ])
        .into_iter()
        .map(|a| a.id)
        .collect();
        assert_eq!(ids, ["kept"]);
    }

    #[test]
    fn the_json_has_the_spec_shape() {
        let mut r = row("a", Some("WS.W"));
        r.begins_at = Some(DateTime::from_timestamp(1_796_493_600, 0).expect("valid"));
        let json = serde_json::to_value(AlertsBody {
            alerts: to_dtos(vec![r]),
        })
        .expect("encodes");
        let a = &json["alerts"][0];
        assert_eq!(a["id"], "a");
        assert_eq!(a["level"], "warning");
        assert_eq!(a["name"], "Winter Storm Warning");
        assert_eq!(a["begins_at"], "2026-12-05T18:00:00Z");
        assert!(a["expires_at"].is_null());
        assert!(a["issued_at"].is_null());
        assert_eq!(a["office"], "National Weather Service Boulder CO");
        assert_eq!(a["sections"], serde_json::json!({ "what": "Snow." }));
        assert_eq!(a["summary"], "WHAT...Snow.");
        assert_eq!(
            a["full_text"],
            "URGENT\nNational Weather Service Boulder CO\n"
        );
    }

    /// A cancellation, an expiry or an upgrade arrives as a listed product of its own.
    #[test]
    fn a_product_that_ends_its_alert_is_dropped() {
        let ending = |id: &str, code: &str, action: &str| {
            let mut r = row(id, Some(code));
            r.body_full = format!(
                "WWUS45 KBOU 051500\nNational Weather Service Boulder CO\n\
                 /O.{action}.KBOU.{code}.0001.000000T0000Z-261206T1200Z/\n"
            );
            r
        };
        let ids: Vec<String> = to_dtos(vec![
            ending("cancelled", "WS.W", "CAN"),
            ending("expired", "WW.Y", "EXP"),
            ending("upgraded", "WW.Y", "UPG"),
            ending("continued", "WI.Y", "CON"),
            ending("new", "FL.A", "NEW"),
        ])
        .into_iter()
        .map(|a| a.id)
        .collect();
        assert_eq!(ids, ["new", "continued"]);
    }

    #[test]
    fn an_empty_body_falls_back_to_the_full_text() {
        let mut r = row("a", Some("WS.W"));
        r.body = String::new();
        r.body_full = "* WHAT...From the full text.".into();
        let dto = to_dtos(vec![r]).pop().expect("kept");
        assert_eq!(dto.sections.what.as_deref(), Some("From the full text."));
    }
}
