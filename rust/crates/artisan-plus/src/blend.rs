//! Custom blend model, ported from the non-GUI part of `plus/blend.py`.
//!
//! A custom blend is a named list of components, each a coffee ID with a ratio.
//! The dialog that edits it is not ported.

use std::collections::HashSet;

/// One component of a custom blend.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    /// Coffee ID (`hr_id`).
    pub coffee: String,
    /// Share of the blend, 0 to 1.
    pub ratio: f64,
}

impl Component {
    /// Creates a component.
    #[must_use]
    pub fn new(coffee: impl Into<String>, ratio: f64) -> Self {
        Self { coffee: coffee.into(), ratio }
    }
}

/// A named custom blend.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CustomBlend {
    /// Blend name.
    pub name: String,
    /// Components, in order.
    pub components: Vec<Component>,
}

impl CustomBlend {
    /// Creates a blend.
    #[must_use]
    pub fn new(name: impl Into<String>, components: Vec<Component>) -> Self {
        Self { name: name.into(), components }
    }

    /// Whether the blend can be used.
    ///
    /// It needs at least two components with no duplicate coffee. If
    /// `available_coffees` is given, every component coffee must be in it. Ratios are
    /// not checked here, as in the Python code.
    #[must_use]
    pub fn is_valid<S: AsRef<str>>(&self, available_coffees: Option<&[S]>) -> bool {
        let coffees: Vec<&str> = self.components.iter().map(|c| c.coffee.as_str()).collect();
        let unique: HashSet<&str> = coffees.iter().copied().collect();
        coffees.len() > 1
            && coffees.len() == unique.len()
            && match available_coffees {
                None => true,
                Some(avail) => coffees.iter().all(|cc| avail.iter().any(|a| a.as_ref() == *cc)),
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_fields() {
        let mut c = Component::new("brazil_santos_123", 0.6);
        assert_eq!(c.coffee, "brazil_santos_123");
        assert_eq!(c.ratio, 0.6);
        c.coffee = "new_coffee_101".into();
        c.ratio = 0.7;
        assert_eq!(c.coffee, "new_coffee_101");
        assert_eq!(c.ratio, 0.7);
        assert_eq!(Component::new("zero", 0.0).ratio, 0.0);
    }

    #[test]
    fn blend_fields_and_mutation() {
        let mut b = CustomBlend::new("Original", vec![Component::new("a", 0.5)]);
        assert_eq!(b.name, "Original");
        b.name = "Renamed".into();
        b.components.push(Component::new("b", 0.5));
        assert_eq!(b.components.len(), 2);
        assert_eq!(b.components[1].coffee, "b");
        let empty = CustomBlend::new("Empty", vec![]);
        assert!(empty.components.is_empty());
    }

    #[test]
    fn valid_two_and_three_component_blends() {
        let two = CustomBlend::new("Valid", vec![Component::new("brazil", 0.6), Component::new("guatemala", 0.4)]);
        assert!(two.is_valid::<&str>(None));
        let three = CustomBlend::new(
            "Three",
            vec![Component::new("brazil", 0.4), Component::new("guatemala", 0.3), Component::new("colombia", 0.3)],
        );
        assert!(three.is_valid::<&str>(None));
    }

    #[test]
    fn invalid_single_empty_or_duplicate() {
        let single = CustomBlend::new("Single", vec![Component::new("only", 1.0)]);
        assert!(!single.is_valid::<&str>(None));
        let empty = CustomBlend::new("Empty", vec![]);
        assert!(!empty.is_valid::<&str>(None));
        let dup = CustomBlend::new("Dup", vec![Component::new("brazil", 0.5), Component::new("brazil", 0.5)]);
        assert!(!dup.is_valid::<&str>(None));
    }

    #[test]
    fn availability_checks() {
        let b = CustomBlend::new("Avail", vec![Component::new("brazil", 0.6), Component::new("guatemala", 0.4)]);
        assert!(b.is_valid(Some(&["brazil", "guatemala", "colombia"])));
        assert!(b.is_valid(Some(&["brazil".to_string(), "guatemala".to_string()])));
        assert!(!b.is_valid(Some(&["brazil"])));
        let empty: [&str; 0] = [];
        assert!(!b.is_valid(Some(&empty)));
        let unavailable = CustomBlend::new(
            "Unavailable",
            vec![Component::new("brazil", 0.6), Component::new("unavailable_coffee", 0.4)],
        );
        assert!(!unavailable.is_valid(Some(&["brazil", "guatemala"])));
        assert!(unavailable.is_valid::<&str>(None));
    }

    #[test]
    fn edge_cases_follow_the_python_rules() {
        let many = CustomBlend::new("Many", (0..10).map(|i| Component::new(format!("coffee_{i}"), 0.1)).collect());
        assert!(many.is_valid::<&str>(None));
        let tiny = CustomBlend::new("Tiny", vec![Component::new("c1", 0.001), Component::new("c2", 0.999)]);
        assert!(tiny.is_valid::<&str>(None));
        let zero = CustomBlend::new("Zero", vec![Component::new("c1", 0.0), Component::new("c2", 1.0)]);
        assert!(zero.is_valid::<&str>(None), "ratios are not checked, as in Python");
        let unicode = CustomBlend::new("Café Especial", vec![Component::new("café_brasileiro", 0.6), Component::new("café_guatemalteco", 0.4)]);
        assert!(unicode.is_valid::<&str>(None));
        assert_eq!(unicode.name, "Café Especial");
        let empty_names = CustomBlend::new("E", vec![Component::new("", 0.6), Component::new("valid_coffee", 0.4)]);
        assert!(empty_names.is_valid::<&str>(None));
        let spaces = CustomBlend::new("W", vec![Component::new("   ", 0.6), Component::new("valid_coffee", 0.4)]);
        assert!(spaces.is_valid::<&str>(None));
    }
}
