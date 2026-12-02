//! MQTT topic filter matching (`+` and `#` wildcards).
//!
//! Mirrors `paho.mqtt.client.topic_matches_sub` as used by `mqttport.py`,
//! including its rule that a filter starting with `$` only matches topics
//! starting with `$` (and vice versa).

/// Returns true when topic `topic` matches subscription filter `sub`.
pub fn topic_matches_sub(sub: &str, topic: &str) -> bool {
    if !sub.is_empty() && !topic.is_empty() && (sub.starts_with('$') != topic.starts_with('$')) {
        return false;
    }
    let sub_levels: Vec<&str> = sub.split('/').collect();
    let topic_levels: Vec<&str> = topic.split('/').collect();
    for (i, level) in sub_levels.iter().enumerate() {
        match *level {
            "#" => return i == sub_levels.len() - 1, // must be the last level
            "+" => {
                if i >= topic_levels.len() {
                    return false;
                }
            }
            _ => {
                if i >= topic_levels.len() || topic_levels[i] != *level {
                    return false;
                }
            }
        }
    }
    sub_levels.len() == topic_levels.len()
}

#[cfg(test)]
mod tests {
    use super::topic_matches_sub as m;

    // Cases ported from the topic behaviour mqttport.py relies on (paho semantics).

    #[test]
    fn exact_match() {
        assert!(m("a/b/c", "a/b/c"));
        assert!(!m("a/b/c", "a/b"));
        assert!(!m("a/b", "a/b/c"));
        assert!(!m("a/b", "a/x"));
    }

    #[test]
    fn single_level_wildcard() {
        assert!(m("a/+/c", "a/b/c"));
        assert!(m("a/+/c", "a//c"));
        assert!(!m("a/+/c", "a/b/d/c"));
        assert!(!m("a/+", "a"));
        assert!(m("+", "a"));
        assert!(m("a/+", "a/"));
    }

    #[test]
    fn multi_level_wildcard() {
        assert!(m("a/#", "a/b"));
        assert!(m("a/#", "a/b/c/d"));
        assert!(m("a/#", "a"), "parent matches foo/#");
        assert!(m("#", "a/b/c"));
        assert!(m("/#", "/a/b"));
        assert!(!m("/#", "a/b"));
        assert!(!m("a/#", "b/a"));
    }

    #[test]
    fn hash_must_be_last() {
        assert!(!m("a/#/c", "a/b/c"));
    }

    #[test]
    fn dollar_topics_are_not_matched_by_leading_wildcards() {
        assert!(!m("#", "$SYS/broker"));
        assert!(!m("+/broker", "$SYS/broker"));
        assert!(m("$SYS/#", "$SYS/broker"));
        assert!(m("$SYS/+", "$SYS/broker"));
    }

    #[test]
    fn empty_filter_matches_only_empty_topic() {
        assert!(m("", ""));
        assert!(!m("", "a"));
        assert!(!m("a", ""));
    }
}
