//! Which function calls which, by name.

use std::collections::{BTreeSet, HashMap};

use crate::parse::{Call, Item};

/// How well a call fits the function that was asked for. Best first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Fit {
    /// `Glob::new()`, or `Self::new()` inside `Glob`.
    Named,
    /// `x.new()`. The type of `x` is unknown, because only a compiler knows it.
    Method,
    /// `Other::new()`.
    Other,
}

/// Callers by the name they call.
pub struct Callers<'a>(HashMap<&'a str, BTreeSet<usize>>);

impl<'a> Callers<'a> {
    pub fn new(items: &'a [Item]) -> Self {
        let mut callers: HashMap<&str, BTreeSet<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            for call in &item.calls {
                callers.entry(&call.name).or_default().insert(index);
            }
        }
        Self(callers)
    }

    /// Items that call something named `name`, with the best fit of their calls.
    pub fn of(&self, items: &[Item], owner: Option<&str>, name: &str) -> Vec<(Fit, usize)> {
        let callers = self.0.get(name).into_iter().flatten();
        callers
            .map(|&index| (fit(&items[index], owner, name), index))
            .collect()
    }
}

/// Who calls a function, as precisely as the syntax allows.
///
/// Sharper than [`Callers::of`], which is kept as it is because published results were made with it.
pub fn lookup(items: &[Item], owner: Option<&str>, name: &str) -> Vec<(Fit, usize)> {
    let owners: Vec<Option<&str>> = items
        .iter()
        .filter(|item| item.is_fn && item.name == name)
        .map(|item| item.owner.as_deref())
        .collect();
    let is_only = owners.len() == 1;
    let has = |owner: Option<&str>| owner.is_some() && owners.contains(&owner);
    let one = |item: &Item, call: &Call| {
        let on_self = call.on_self || call.owner.as_deref() == Some("Self");
        let of = if on_self {
            item.owner.as_deref()
        } else {
            call.owner.as_deref()
        };
        // `self.x()` can reach a trait's or, through `Deref`, another type's function.
        if of.is_some() && (of == owner || (owner.is_none() && has(of))) {
            Fit::Named
        } else if on_self && has(of) {
            Fit::Other
        } else if on_self || of.is_none() {
            if is_only { Fit::Named } else { Fit::Method }
        } else {
            Fit::Other
        }
    };
    let best = |(index, item): (usize, &Item)| {
        let calls = item.calls.iter().filter(|call| call.name == name);
        Some((calls.map(|call| one(item, call)).min()?, index))
    };
    items.iter().enumerate().filter_map(best).collect()
}

/// Splits `Glob::new` into the type and the name.
pub fn split(name: &str) -> (Option<&str>, &str) {
    match name.rsplit_once("::") {
        Some((owner, name)) => (Some(owner), name),
        None => (None, name),
    }
}

fn fit(item: &Item, owner: Option<&str>, name: &str) -> Fit {
    let calls = || item.calls.iter().filter(|call| call.name == name);
    let is_exact = calls().any(|c| c.owner.as_deref() == owner);
    let own = |c: &str| c == "Self" && item.owner.as_deref() == owner;
    if (owner.is_some() && is_exact) || calls().any(|c| c.owner.as_deref().is_some_and(own)) {
        Fit::Named
    } else if calls().any(|c| c.owner.is_none()) {
        Fit::Method
    } else {
        Fit::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{File, parse};

    fn callers(code: &str, name: &str) -> Vec<(Fit, String)> {
        let items = parse::items(&[File::new("a.rs", code)]).unwrap();
        let (owner, name) = split(name);
        let found = lookup(&items, owner, name).into_iter();
        found.map(|(fit, i)| (fit, items[i].name.clone())).collect()
    }

    #[test]
    fn self_tells_the_type() {
        let code = "impl A { fn f(&self) {} fn a(&self) { self.f(); } }
                    impl B { fn f(&self) {} fn b(&self) { self.f(); } fn c(x: X) { x.f(); } }";
        let expected = [
            (Fit::Named, "a".to_owned()),
            (Fit::Other, "b".to_owned()),
            (Fit::Method, "c".to_owned()),
        ];
        assert_eq!(callers(code, "A::f"), expected);
        // Without a type, both are asked for.
        let expected = [Fit::Named, Fit::Named, Fit::Method];
        let fits: Vec<Fit> = callers(code, "f").into_iter().map(|c| c.0).collect();
        assert_eq!(fits, expected);
    }

    #[test]
    fn a_name_defined_once_is_sure_and_self_can_reach_another_type() {
        let code = "impl A { fn once(&self) {} } fn a(x: A) { x.once(); }";
        assert_eq!(callers(code, "A::once"), [(Fit::Named, "a".to_owned())]);
        let code = "impl T { fn f(&self) {} } impl U { fn f(&self) {} }
                    impl C { fn c(&self) { self.f(); } }";
        assert_eq!(callers(code, "T::f"), [(Fit::Method, "c".to_owned())]);
    }

    #[test]
    fn free_functions() {
        let code = "fn go() {} fn a() { go(); } fn b() { m::go(); }";
        let names: Vec<_> = callers(code, "go").into_iter().map(|c| c.1).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
