//! Scheduled roast items, the data model of `plus/schedule.py`.
//!
//! The Python module is mostly the scheduler UI. Only the item shape is ported.

use serde::{Deserialize, Serialize};

/// A planned roast on the schedule.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScheduledItem {
    /// Server ObjectId.
    #[serde(default, rename = "_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Date as `YYYY-MM-DD`.
    #[serde(default)]
    pub date: String,
    /// Number of roasts planned.
    #[serde(default)]
    pub count: i64,
    /// Title.
    #[serde(default)]
    pub title: String,
    /// Planned batch size in kg.
    #[serde(default)]
    pub amount: f64,
    /// Default loss in percent, or `None` to let the server calculate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss: Option<f64>,
    /// Location ID.
    #[serde(default)]
    pub location: String,
    /// Coffee ID. Set only if no blend is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coffee: Option<String>,
    /// Blend ID. Set only if no coffee is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<String>,
    /// Target machine name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Target user UUID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Nickname of the target user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    /// roast_id of the template profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Free text.
    #[serde(default)]
    pub note: String,
    /// roast_ids of roasts already completed for this item.
    #[serde(default)]
    pub roasts: Vec<String>,
}

impl ScheduledItem {
    /// Whether the item names a coffee or a blend (exactly one is expected).
    #[must_use]
    pub fn has_product(&self) -> bool {
        self.coffee.is_some() || self.blend.is_some()
    }

    /// Roasts still to do: `count` minus the completed ones, not below zero.
    #[must_use]
    pub fn remaining(&self) -> i64 {
        (self.count - i64::try_from(self.roasts.len()).unwrap_or(i64::MAX)).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_server_item() {
        let json = r#"{"_id": "s1", "date": "2026-03-01", "count": 3, "title": "Morning",
                       "amount": 12.5, "location": "store1", "coffee": "c1",
                       "roasts": ["r1"], "note": "light"}"#;
        let item: ScheduledItem = serde_json::from_str(json).unwrap();
        assert_eq!(item.id.as_deref(), Some("s1"));
        assert!(item.has_product());
        assert_eq!(item.remaining(), 2);
        assert_eq!(item.blend, None);
    }

    #[test]
    fn remaining_never_negative_and_product_required() {
        let item = ScheduledItem { count: 1, roasts: vec!["a".into(), "b".into()], ..ScheduledItem::default() };
        assert_eq!(item.remaining(), 0);
        assert!(!item.has_product());
    }
}
