use super::*;
use crate::spending::Payments;

pub(super) struct Revision {
    pub local_id: u64,
    pub incoming_uid: Option<uuid::Uuid>,
    pub proposed: Payments,
    pub selected: bool,
    pub conflict: bool,
    pub before: String,
}

impl Revision {
    pub fn plan(local: &Member, incoming: &Member) -> Option<Self> {
        let (proposed, conflict) = local
            .payments
            .supplement(&incoming.payments, local.end == incoming.end)?;
        Some(Self {
            local_id: local.id,
            incoming_uid: incoming.uid,
            proposed,
            selected: !conflict,
            conflict,
            before: local.payments.amount(),
        })
    }
}

// Claim exact IDs before matching old backups so a legacy row cannot steal a known account.
pub(super) fn matches<'a>(local: &'a [Member], incoming: &[Member]) -> Vec<Option<&'a Member>> {
    let by_uid: HashMap<_, _> = local.iter().filter_map(|m| Some((m.uid?, m))).collect();
    let by_id: HashMap<_, _> = local.iter().map(|m| (m.id, m)).collect();
    let mut found: Vec<_> = incoming
        .iter()
        .map(|m| by_uid.get(&m.uid?).copied())
        .collect();
    let mut used: HashSet<_> = found.iter().flatten().map(|m| m.id).collect();
    let name = |m: &Member| m.name.trim().to_lowercase();
    for (row, slot) in incoming.iter().zip(&mut found) {
        if slot.is_none()
            && let Some(&m) = by_id.get(&row.id)
            && (m.uid.is_none() || row.uid.is_none())
            && (m.end == row.end || !row.payments.is_empty() || !m.payments.is_empty())
            && name(m) == name(row)
            && used.insert(m.id)
        {
            *slot = Some(m);
        }
    }
    let mut legacy = HashMap::new();
    let mut identified = HashMap::new();
    for m in local.iter().rev().filter(|m| !used.contains(&m.id)) {
        let group = if m.uid.is_none() {
            &mut legacy
        } else {
            &mut identified
        };
        group
            .entry((name(m), m.end))
            .or_insert_with(Vec::new)
            .push(m);
    }
    for (row, slot) in incoming.iter().zip(&mut found) {
        if slot.is_some() {
            continue;
        }
        let key = (name(row), row.end);
        if row.uid.is_none() {
            *slot = identified.get_mut(&key).and_then(Vec::pop);
        }
        if slot.is_none() {
            *slot = legacy.get_mut(&key).and_then(Vec::pop);
        }
    }
    found
}
