//! The next Baseline of one Object, from the states after a sync applied.

use crate::merge::{Attrs, ObjectState};

/// What the Baseline of an Object becomes. `after_project` and `after_code`
/// are the two sides once everything the sync decided has been applied.
///
/// Per attribute: where both sides now agree the Baseline takes that
/// value; where they still differ (an unresolved conflict, a deletion that
/// was not allowed) the old value stays, so the difference is found again
/// next time. `None`: the Object is gone from both sides and from the
/// Baseline.
pub fn settle(
    old: Option<&ObjectState>,
    after_project: Option<&ObjectState>,
    after_code: Option<&ObjectState>,
) -> Option<ObjectState> {
    match (after_project, after_code) {
        (Some(p), Some(c)) if p == c => Some(p.clone()),
        (Some(p), Some(c)) => {
            let mut out = ObjectState::default();
            let keys: std::collections::BTreeSet<&String> = p
                .elements
                .keys()
                .chain(c.elements.keys())
                .chain(old.into_iter().flat_map(|o| o.elements.keys()))
                .collect();
            for k in keys {
                let (pe, ce, oe) = (
                    p.elements.get(k),
                    c.elements.get(k),
                    old.and_then(|o| o.elements.get(k)),
                );
                let merged: Option<Attrs> = match (pe, ce) {
                    (Some(a), Some(b)) if a == b => Some(a.clone()),
                    (Some(a), Some(b)) => {
                        let mut m = Attrs::new();
                        let names: std::collections::BTreeSet<&String> = a
                            .keys()
                            .chain(b.keys())
                            .chain(oe.into_iter().flat_map(|o| o.keys()))
                            .collect();
                        for n in names {
                            let (av, bv) = (a.get(n), b.get(n));
                            let v = if av == bv {
                                av
                            } else {
                                oe.and_then(|o| o.get(n))
                            };
                            if let Some(v) = v {
                                m.insert(n.clone(), v.clone());
                            }
                        }
                        Some(m)
                    }
                    _ => oe.cloned(),
                };
                if let Some(m) = merged {
                    out.elements.insert(k.clone(), m);
                }
            }
            Some(out)
        }
        // present on one side only: still undecided, or never agreed
        _ => old.cloned(),
    }
}
