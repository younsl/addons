//! Plans the membership changes that make a team or an organization match
//! its spec. Logins compare case-insensitively, as on GitHub.

use std::collections::BTreeSet;

use crate::github::{OrgRole, Role};

pub fn lower(logins: &[String]) -> BTreeSet<String> {
    logins.iter().map(|l| l.to_ascii_lowercase()).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desired {
    pub maintainers: BTreeSet<String>,
    pub members: BTreeSet<String>,
}

impl Desired {
    /// A login listed in both roles is kept as a maintainer.
    pub fn from_spec(maintainers: &[String], members: &[String]) -> Self {
        let maintainers: BTreeSet<String> =
            maintainers.iter().map(|l| l.to_ascii_lowercase()).collect();
        let members = members
            .iter()
            .map(|l| l.to_ascii_lowercase())
            .filter(|l| !maintainers.contains(l))
            .collect();
        Self {
            maintainers,
            members,
        }
    }

    fn contains(&self, login: &str) -> bool {
        self.maintainers.contains(login) || self.members.contains(login)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Actual {
    pub maintainers: BTreeSet<String>,
    pub members: BTreeSet<String>,
    pub pending: BTreeSet<String>,
}

impl Actual {
    pub fn new(maintainers: Vec<String>, members: Vec<String>, pending: Vec<String>) -> Self {
        let lower = |v: Vec<String>| -> BTreeSet<String> {
            v.into_iter().map(|l| l.to_ascii_lowercase()).collect()
        };
        Self {
            maintainers: lower(maintainers),
            members: lower(members),
            pending: lower(pending),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Add { login: String, role: Role },
    Remove { login: String },
}

/// Adds and role changes come before removals, so a team never loses its
/// last maintainer midway. A pending invitation counts as present.
pub fn plan(desired: &Desired, actual: &Actual) -> Vec<Change> {
    let mut changes = Vec::new();
    for (wanted, role, have) in [
        (&desired.maintainers, Role::Maintainer, &actual.maintainers),
        (&desired.members, Role::Member, &actual.members),
    ] {
        for login in wanted {
            if !have.contains(login) && !actual.pending.contains(login) {
                changes.push(Change::Add {
                    login: login.clone(),
                    role,
                });
            }
        }
    }
    let present: BTreeSet<&String> = actual
        .maintainers
        .iter()
        .chain(&actual.members)
        .chain(&actual.pending)
        .collect();
    for login in present {
        if !desired.contains(login) {
            changes.push(Change::Remove {
                login: login.clone(),
            });
        }
    }
    changes
}

/// The organization as listed on GitHub.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrgActual {
    pub admins: BTreeSet<String>,
    pub members: BTreeSet<String>,
    pub pending: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgChange {
    pub login: String,
    pub role: OrgRole,
    /// Not in the organization yet, so its account is checked first.
    pub joins: bool,
}

/// Promotes listed owners, adds listed members that are missing, and
/// demotes to member the owners this resource promoted earlier and no longer
/// lists. Owners it never promoted, and members that are owners, are left
/// alone. A pending invitation counts as present.
pub fn plan_org(
    owners: &BTreeSet<String>,
    members: &BTreeSet<String>,
    applied_owners: &BTreeSet<String>,
    actual: &OrgActual,
) -> Vec<OrgChange> {
    let present = |l: &String| {
        actual.admins.contains(l) || actual.members.contains(l) || actual.pending.contains(l)
    };
    let mut changes = Vec::new();
    for login in owners {
        if !actual.admins.contains(login) && !actual.pending.contains(login) {
            changes.push(OrgChange {
                login: login.clone(),
                role: OrgRole::Admin,
                joins: !actual.members.contains(login),
            });
        }
    }
    for login in members.difference(owners) {
        if !present(login) {
            changes.push(OrgChange {
                login: login.clone(),
                role: OrgRole::Member,
                joins: true,
            });
        }
    }
    for login in applied_owners.difference(owners) {
        if actual.admins.contains(login) {
            changes.push(OrgChange {
                login: login.clone(),
                role: OrgRole::Member,
                joins: false,
            });
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn desired_lowercases_and_prefers_maintainer() {
        let d = Desired::from_spec(&v(&["Alice", "bob"]), &v(&["ALICE", "Carol"]));
        assert_eq!(d.maintainers, ["alice", "bob"].map(String::from).into());
        assert_eq!(d.members, ["carol"].map(String::from).into());
    }

    #[test]
    fn empty_team_gets_everyone_added() {
        let d = Desired::from_spec(&v(&["alice"]), &v(&["bob"]));
        let changes = plan(&d, &Actual::default());
        assert_eq!(
            changes,
            vec![
                Change::Add {
                    login: "alice".into(),
                    role: Role::Maintainer
                },
                Change::Add {
                    login: "bob".into(),
                    role: Role::Member
                },
            ]
        );
    }

    #[test]
    fn in_sync_team_needs_nothing() {
        let d = Desired::from_spec(&v(&["alice"]), &v(&["bob"]));
        let a = Actual::new(v(&["Alice"]), v(&["BOB"]), vec![]);
        assert_eq!(plan(&d, &a), vec![]);
    }

    #[test]
    fn role_changes_and_removals_in_order() {
        let d = Desired::from_spec(&v(&["bob"]), &v(&["alice"]));
        let a = Actual::new(v(&["alice", "bot"]), v(&["bob", "eve"]), vec![]);
        assert_eq!(
            plan(&d, &a),
            vec![
                Change::Add {
                    login: "bob".into(),
                    role: Role::Maintainer
                },
                Change::Add {
                    login: "alice".into(),
                    role: Role::Member
                },
                Change::Remove {
                    login: "bot".into()
                },
                Change::Remove {
                    login: "eve".into()
                },
            ]
        );
    }

    #[test]
    fn pending_invitations_count_as_present() {
        let d = Desired::from_spec(&v(&["alice"]), &[]);
        let a = Actual::new(vec![], vec![], v(&["Alice", "stale"]));
        assert_eq!(
            plan(&d, &a),
            vec![Change::Remove {
                login: "stale".into()
            }]
        );
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn lower_normalizes() {
        assert_eq!(
            lower(&v(&["Alice", "ALICE", "bob"])),
            set(&["alice", "bob"])
        );
    }

    #[test]
    fn org_plan_promotes_adds_and_demotes() {
        let actual = OrgActual {
            admins: set(&["root", "old-owner", "manual-owner"]),
            members: set(&["bob"]),
            pending: set(&["invited"]),
        };
        let changes = plan_org(
            &set(&["bob", "newcomer"]),
            &set(&["carol", "manual-owner", "invited", "bob"]),
            &set(&["old-owner", "bob"]),
            &actual,
        );
        assert_eq!(
            changes,
            vec![
                OrgChange {
                    login: "bob".into(),
                    role: OrgRole::Admin,
                    joins: false
                },
                OrgChange {
                    login: "newcomer".into(),
                    role: OrgRole::Admin,
                    joins: true
                },
                OrgChange {
                    login: "carol".into(),
                    role: OrgRole::Member,
                    joins: true
                },
                OrgChange {
                    login: "old-owner".into(),
                    role: OrgRole::Member,
                    joins: false
                },
            ]
        );
    }

    #[test]
    fn org_plan_is_empty_when_in_sync() {
        let actual = OrgActual {
            admins: set(&["alice"]),
            members: set(&["bob"]),
            pending: BTreeSet::new(),
        };
        let changes = plan_org(&set(&["alice"]), &set(&["bob"]), &set(&["alice"]), &actual);
        assert_eq!(changes, vec![]);
    }
}
