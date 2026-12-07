use std::collections::HashMap;

use poph_types::OrgId;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::error::TransitionOutcome;

pub struct ActorProfiles<'a>(pub(crate) &'a Store);

impl ActorProfiles<'_> {
    pub fn remember(
        &self,
        org: OrgId,
        actor_id: &str,
        display_name: &str,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let actor_id = actor_id.to_owned();
        let display_name = display_name.to_owned();
        let now = self.0.now();
        self.0.write(move |conn| {
            let current: Option<String> = conn
                .query_row(
                    "SELECT display_name FROM actor_profiles
                      WHERE org_id = ?1 AND actor_id = ?2",
                    params![text_org, actor_id],
                    |row| row.get(0),
                )
                .optional()?;
            if current.as_deref() == Some(display_name.as_str()) {
                return Ok(false);
            }
            conn.execute(
                "INSERT INTO actor_profiles (org_id, actor_id, display_name, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (org_id, actor_id)
                 DO UPDATE SET display_name = excluded.display_name,
                               updated_at = excluded.updated_at",
                params![text_org, actor_id, display_name, now],
            )?;
            Ok(true)
        })
    }

    pub fn names_for(
        &self,
        org: OrgId,
        actor_ids: &[String],
    ) -> TransitionOutcome<HashMap<String, String>> {
        if actor_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let text_org = org.to_string();
        let values = actor_ids.to_vec();
        let placeholders = (2..=values.len() + 1)
            .map(|position| format!("?{position}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT actor_id, display_name FROM actor_profiles
              WHERE org_id = ?1 AND actor_id IN ({placeholders})"
        );
        self.0.read(move |conn| {
            let mut parameters: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(text_org)];
            parameters.extend(values.into_iter().map(rusqlite::types::Value::Text));
            let mut statement = conn.prepare(&sql)?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
            let mut names = HashMap::new();
            for row in rows {
                let (actor_id, display_name) = row?;
                names.insert(actor_id, display_name);
            }
            Ok(names)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    use poph_types::OrgId;
    use rusqlite::OptionalExtension;

    use crate::model::NewOrg;
    use crate::{Store, TransitionOutcome};

    struct Scenario {
        folder: PathBuf,
        store: Store,
    }

    impl Scenario {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let folder = std::env::temp_dir().join(format!(
                "poph-actor-profiles-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).expect("creates the test folder");
            let clock = Arc::new({
                let ticks = Arc::new(AtomicI64::new(1_000));
                move || ticks.fetch_add(10, Ordering::SeqCst)
            });
            let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the database")
                .with_clock(clock);
            Self { folder, store }
        }

        fn store(&self) -> &Store {
            &self.store
        }

        fn org(&self, slug: &str) -> OrgId {
            self.store
                .orgs()
                .create(NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: "{}".to_owned(),
                })
                .expect("creates the org")
                .id
        }

        fn updated_at(&self, org: OrgId, actor_id: &str) -> TransitionOutcome<Option<i64>> {
            self.store.read(|conn| {
                let updated_at = conn
                    .query_row(
                        "SELECT updated_at FROM actor_profiles
                          WHERE org_id = ?1 AND actor_id = ?2",
                        rusqlite::params![org.to_string(), actor_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                Ok(updated_at)
            })
        }
    }

    impl Drop for Scenario {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn migration_creates_actor_profiles() {
        let scenario = Scenario::new("migration");
        assert_eq!(
            scenario
                .store()
                .columns("actor_profiles")
                .expect("actor_profiles columns"),
            vec![
                "org_id".to_owned(),
                "actor_id".to_owned(),
                "display_name".to_owned(),
                "updated_at".to_owned(),
            ]
        );
    }

    #[test]
    fn remember_writes_and_names_for_reads_the_known_names() {
        let scenario = Scenario::new("remember");
        let org = scenario.org("remember");
        let profiles = scenario.store().actor_profiles();

        assert!(
            profiles
                .remember(org, "user:one", "Ana Souza")
                .expect("remembers the first profile")
        );
        assert!(
            profiles
                .remember(org, "user:two", "Bia Lima")
                .expect("remembers the second profile")
        );
        let names = profiles
            .names_for(
                org,
                &[
                    "user:one".to_owned(),
                    "user:two".to_owned(),
                    "user:missing".to_owned(),
                ],
            )
            .expect("reads the names");
        assert_eq!(
            names,
            std::collections::HashMap::from([
                ("user:one".to_owned(), "Ana Souza".to_owned()),
                ("user:two".to_owned(), "Bia Lima".to_owned()),
            ])
        );
        assert!(
            profiles
                .names_for(org, &[])
                .expect("reads no names")
                .is_empty()
        );
    }

    #[test]
    fn second_identical_remember_writes_nothing() {
        let scenario = Scenario::new("unchanged");
        let org = scenario.org("unchanged");
        let profiles = scenario.store().actor_profiles();

        assert!(
            profiles
                .remember(org, "user:one", "Ana Souza")
                .expect("remembers the first profile")
        );
        let written_at = scenario
            .updated_at(org, "user:one")
            .expect("reads updated_at");
        assert!(written_at.is_some());
        assert!(
            !profiles
                .remember(org, "user:one", "Ana Souza")
                .expect("remembers the unchanged profile")
        );
        assert_eq!(
            scenario
                .updated_at(org, "user:one")
                .expect("reads updated_at"),
            written_at
        );
    }

    #[test]
    fn remember_replaces_a_changed_name() {
        let scenario = Scenario::new("rename");
        let org = scenario.org("rename");
        let profiles = scenario.store().actor_profiles();

        assert!(
            profiles
                .remember(org, "user:one", "Ana Souza")
                .expect("remembers the first profile")
        );
        assert!(
            profiles
                .remember(org, "user:one", "Ana Ribeiro")
                .expect("remembers the changed profile")
        );
        let names = profiles
            .names_for(org, &["user:one".to_owned()])
            .expect("reads the names");
        assert_eq!(
            names.get("user:one").map(String::as_str),
            Some("Ana Ribeiro")
        );
    }

    #[test]
    fn names_do_not_cross_orgs() {
        let scenario = Scenario::new("orgs");
        let first = scenario.org("first");
        let second = scenario.org("second");
        let profiles = scenario.store().actor_profiles();

        profiles
            .remember(first, "user:one", "Ana Souza")
            .expect("remembers in the first org");
        profiles
            .remember(second, "user:one", "Ana Ribeiro")
            .expect("remembers in the second org");
        let names = profiles
            .names_for(first, &["user:one".to_owned()])
            .expect("reads the names");
        assert_eq!(names.get("user:one").map(String::as_str), Some("Ana Souza"));
    }
}
