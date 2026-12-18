use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, Agent, ClaimOutcome, ConnectOutcome, Holder, IntegrationChange, Org,
    PAIRING_REJECTION_FIELD, PairingRejection, Store,
};
use poph_types::{AgentId, DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::{Value, json};

const NOW: i64 = 1_760_000_000_000;

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-phone-claim-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(|| NOW));
        Self {
            folder,
            store: Arc::new(store),
        }
    }

    fn store(&self) -> &Store {
        &self.store
    }

    fn connection(&self) -> Connection {
        Connection::open(self.folder.join("harness.db")).expect("opens to check")
    }

    fn count(&self, sql: &str) -> i64 {
        self.connection()
            .query_row(sql, [], |row| row.get(0))
            .expect("counts the rows")
    }

    fn org(&self, slug: &str) -> Org {
        self.store()
            .orgs()
            .create(poph_store::NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn agent(&self, org: OrgId, slug: &str) -> Agent {
        self.store()
            .agents()
            .create(
                org,
                poph_store::NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..poph_store::NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn channel(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        configuration: Value,
    ) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the channel")
    }

    fn archived_channel(
        &self,
        org: OrgId,
        agent: AgentId,
        configuration: Value,
    ) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                Some(agent),
                "whatsapp".to_owned(),
                "archived".to_owned(),
                configuration,
                None,
            )
            .expect("creates the archived channel")
    }

    fn connected(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        phone: &str,
        configuration: Value,
    ) -> AdminIntegration {
        let mut configuration = configuration;
        if let Some(object) = configuration.as_object_mut() {
            object.insert("phone".to_owned(), Value::String(phone.to_owned()));
        }
        let channel = self.channel(org, agent, configuration);
        self.connect(org, id_of(&channel));
        channel
    }

    fn connect(&self, org: OrgId, integration: IntegrationId) {
        let token = self
            .store()
            .connection_token(org, integration)
            .expect("reads the token")
            .expect("the integration has a token");
        self.store()
            .connect_integration(org, integration, token, None)
            .expect("connects the integration");
    }

    fn config(&self, org: OrgId, integration: IntegrationId) -> Value {
        self.store()
            .get_org_integration(org, integration)
            .expect("reads the integration")
            .configuration
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn id_of(item: &AdminIntegration) -> IntegrationId {
    item.id.parse().expect("integration id")
}

#[test]
fn holder_in_the_same_org_is_reported_with_its_assistant() {
    let scenario = Scenario::new("same-org");
    let org = scenario.org("same");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000001";
    let holder = scenario.connected(
        org.id,
        Some(agent.id),
        phone,
        json!({"instance": "poph-holder", "keep": true}),
    );
    let claimant = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-claimant", "phone": "5511900000099", "keep": "value"}),
    );

    let outcome = scenario
        .store()
        .claim_integration_phone(org.id, id_of(&claimant), "+55 (11) 90000-0001")
        .expect("claims the phone");

    assert_eq!(
        outcome,
        ClaimOutcome::InUse {
            holder_org: org.id,
            holder_integration: id_of(&holder),
            holder_agent: Some(agent.id),
            same_org: true,
        }
    );
    let updated = scenario
        .store()
        .get_org_integration(org.id, id_of(&claimant))
        .expect("reads the claimant");
    assert_eq!(updated.configuration["phone"], "5511900000099");
    assert_eq!(updated.configuration["instance"], "poph-claimant");
    assert_eq!(updated.configuration["keep"], "value");
    assert_eq!(
        updated.pairing_rejection,
        Some(PairingRejection {
            code: "number_in_use".to_owned(),
            phone: phone.to_owned(),
            at: NOW,
        })
    );
    assert_eq!(
        updated.configuration["pairing_rejection"],
        json!({"code": "number_in_use", "phone": phone, "at": NOW})
    );
    assert_eq!(updated.version, claimant.version);
    let unchanged = scenario
        .store()
        .get_org_integration(org.id, id_of(&holder))
        .expect("reads the holder");
    assert_eq!(unchanged.configuration, holder.configuration);
    assert_eq!(unchanged.version, holder.version);

    let holder_view = scenario
        .store()
        .phone_holder("+55 (11) 90000-0001", None)
        .expect("reads the holder")
        .expect("the number has a holder");
    assert_eq!(
        holder_view,
        Holder {
            org: org.id,
            integration: id_of(&holder),
            agent: Some(agent.id),
            agent_name: Some("Agent support".to_owned()),
        }
    );
    assert_eq!(
        scenario
            .store()
            .phone_holder(phone, Some(id_of(&holder)))
            .expect("reads the holder"),
        None
    );
}

#[test]
fn holder_in_another_org_is_reported_without_leaking_it_into_the_configuration() {
    let scenario = Scenario::new("other-org");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent_a = scenario.agent(org_a.id, "support");
    let agent_b = scenario.agent(org_b.id, "other");
    let phone = "5511900000002";
    let holder = scenario.connected(
        org_b.id,
        Some(agent_b.id),
        phone,
        json!({"instance": "poph-other"}),
    );
    let claimant = scenario.channel(
        org_a.id,
        Some(agent_a.id),
        json!({"instance": "poph-claimant", "keep": "value"}),
    );

    let outcome = scenario
        .store()
        .claim_integration_phone(org_a.id, id_of(&claimant), phone)
        .expect("claims the phone");

    assert_eq!(
        outcome,
        ClaimOutcome::InUse {
            holder_org: org_b.id,
            holder_integration: id_of(&holder),
            holder_agent: Some(agent_b.id),
            same_org: false,
        }
    );
    let updated = scenario
        .store()
        .get_org_integration(org_a.id, id_of(&claimant))
        .expect("reads the claimant");
    assert!(updated.configuration.get("phone").is_none());
    assert_eq!(updated.configuration["keep"], "value");
    assert_eq!(
        updated.pairing_rejection,
        Some(PairingRejection::number_in_use(phone, NOW))
    );
    let serialized = serde_json::to_string(&updated.configuration).expect("serializes");
    assert!(!serialized.contains(&org_b.id.to_string()), "{serialized}");
    assert!(
        !serialized.contains(&id_of(&holder).to_string()),
        "{serialized}"
    );
    assert!(!serialized.contains("poph-other"), "{serialized}");

    let holder_view = scenario
        .store()
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the number has a holder");
    assert_eq!(holder_view.org, org_b.id);
    assert_eq!(holder_view.integration, id_of(&holder));
    assert_eq!(holder_view.agent, Some(agent_b.id));
    assert_eq!(holder_view.agent_name.as_deref(), Some("Agent other"));
    let holder_after = scenario
        .store()
        .get_org_integration(org_b.id, id_of(&holder))
        .expect("reads the holder");
    assert_eq!(holder_after.configuration, holder.configuration);
    assert_eq!(holder_after.version, holder.version);
}

#[test]
fn disconnected_channel_with_the_same_number_is_not_a_holder() {
    let scenario = Scenario::new("disconnected");
    let org = scenario.org("old");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000003";
    let old = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-old", "phone": phone}),
    );
    let claimant = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-new"}));

    let outcome = scenario
        .store()
        .claim_integration_phone(org.id, id_of(&claimant), phone)
        .expect("claims the phone");

    assert_eq!(outcome, ClaimOutcome::Claimed { changed: true });
    assert_eq!(
        scenario
            .store()
            .phone_holder(phone, None)
            .expect("reads the holder"),
        None
    );
    let updated = scenario
        .store()
        .get_org_integration(org.id, id_of(&claimant))
        .expect("reads the claimant");
    assert_eq!(updated.configuration["phone"], phone);
    assert!(updated.pairing_rejection.is_none());
    let old_after = scenario
        .store()
        .get_org_integration(org.id, id_of(&old))
        .expect("reads the old channel");
    assert_eq!(old_after.configuration, old.configuration);
}

#[test]
fn archived_channel_with_the_same_number_is_not_a_holder() {
    let scenario = Scenario::new("archived");
    let org = scenario.org("archived");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000004";
    let archived = scenario.archived_channel(
        org.id,
        agent.id,
        json!({"instance": "poph-archived", "phone": phone}),
    );
    scenario.connect(org.id, id_of(&archived));
    let claimant = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-claimant"}));

    let outcome = scenario
        .store()
        .claim_integration_phone(org.id, id_of(&claimant), phone)
        .expect("claims the phone");

    assert_eq!(outcome, ClaimOutcome::Claimed { changed: true });
    assert_eq!(
        scenario
            .store()
            .phone_holder(phone, None)
            .expect("reads the holder"),
        None
    );
    let updated = scenario
        .store()
        .get_org_integration(org.id, id_of(&claimant))
        .expect("reads the claimant");
    assert_eq!(updated.configuration["phone"], phone);
    assert!(updated.pairing_rejection.is_none());
}

#[test]
fn own_number_claim_is_unchanged() {
    let scenario = Scenario::new("own");
    let org = scenario.org("own");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000005";
    let channel = scenario.connected(
        org.id,
        Some(agent.id),
        phone,
        json!({"instance": "poph-own", "keep": "value"}),
    );

    let outcome = scenario
        .store()
        .claim_integration_phone(org.id, id_of(&channel), phone)
        .expect("claims the phone");

    assert_eq!(outcome, ClaimOutcome::Claimed { changed: false });
    let after = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    assert_eq!(after.configuration, channel.configuration);
    assert_eq!(after.version, channel.version);
    let holder_view = scenario
        .store()
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the connected channel is the holder");
    assert_eq!(holder_view.integration, id_of(&channel));
    assert_eq!(holder_view.agent, Some(agent.id));
}

#[test]
fn successful_claim_clears_a_previous_rejection_and_preserves_other_keys() {
    let scenario = Scenario::new("clear-on-claim");
    let org = scenario.org("claim");
    let agent = scenario.agent(org.id, "support");
    let channel = scenario.channel(
        org.id,
        Some(agent.id),
        json!({
            "instance": "poph-clean",
            "keep": "value",
            "pairing_rejection": {"code": "number_in_use", "phone": "5511900000000", "at": 1}
        }),
    );
    assert!(channel.pairing_rejection.is_some());
    let phone = "5511900000006";

    let outcome = scenario
        .store()
        .claim_integration_phone(org.id, id_of(&channel), phone)
        .expect("claims the phone");

    assert_eq!(outcome, ClaimOutcome::Claimed { changed: true });
    let after = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    assert_eq!(after.configuration["phone"], phone);
    assert_eq!(after.configuration["instance"], "poph-clean");
    assert_eq!(after.configuration["keep"], "value");
    assert!(after.configuration.get(PAIRING_REJECTION_FIELD).is_none());
    assert!(after.pairing_rejection.is_none());
    assert_eq!(after.version, channel.version);
    let repeated = scenario
        .store()
        .claim_integration_phone(org.id, id_of(&channel), phone)
        .expect("claims the phone again");
    assert_eq!(repeated, ClaimOutcome::Claimed { changed: false });
}

#[test]
fn claiming_the_same_number_clears_a_stale_rejection() {
    let scenario = Scenario::new("stale");
    let org = scenario.org("stale");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000012";
    let channel = scenario.channel(
        org.id,
        Some(agent.id),
        json!({
            "instance": "poph-stale",
            "phone": phone,
            "pairing_rejection": {"code": "number_in_use", "phone": "5511900000013", "at": 1}
        }),
    );

    let outcome = scenario
        .store()
        .claim_integration_phone(org.id, id_of(&channel), phone)
        .expect("claims the phone");

    assert_eq!(outcome, ClaimOutcome::Claimed { changed: true });
    let after = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    assert_eq!(after.configuration["phone"], phone);
    assert_eq!(after.configuration["instance"], "poph-stale");
    assert!(after.pairing_rejection.is_none());
}

#[test]
fn concurrent_claims_produce_exactly_one_claimed() {
    let scenario = Scenario::new("race");
    let org = scenario.org("race");
    let agent = scenario.agent(org.id, "support");
    let first = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-first"}));
    let second = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-second"}));
    scenario.connect(org.id, id_of(&first));
    scenario.connect(org.id, id_of(&second));
    let phone = "5511900000014";

    let spawn_claim = |integration: IntegrationId| {
        let store = Arc::clone(&scenario.store);
        std::thread::spawn(move || {
            store
                .claim_integration_phone(org.id, integration, phone)
                .expect("claims the phone")
        })
    };
    let first_handle = spawn_claim(id_of(&first));
    let second_handle = spawn_claim(id_of(&second));
    let outcomes = [
        first_handle.join().expect("first thread"),
        second_handle.join().expect("second thread"),
    ];

    let claimed = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, ClaimOutcome::Claimed { changed: true }))
        .count();
    let in_use = outcomes
        .iter()
        .filter(|outcome| {
            matches!(
                outcome,
                ClaimOutcome::InUse {
                    same_org: true,
                    holder_agent: Some(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(claimed, 1, "{outcomes:?}");
    assert_eq!(in_use, 1, "{outcomes:?}");
    assert_eq!(
        scenario.count(&format!(
            "SELECT count(*) FROM integrations WHERE json_extract(config_json, '$.phone') = '{phone}'"
        )),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT count(*) FROM integrations WHERE json_extract(config_json, '$.pairing_rejection.code') = 'number_in_use'"
        ),
        1
    );
}

#[test]
fn reconnect_with_a_holders_number_leaves_the_holder_unchanged() {
    let scenario = Scenario::new("reconnect-holder");
    let org = scenario.org("reconnect");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000015";
    let holder = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-holder", "keep": "holder"}),
    );
    let claimed = scenario
        .store()
        .connect_integration_with_phone(org.id, id_of(&holder), phone)
        .expect("connects the holder");
    assert_eq!(claimed, ClaimOutcome::Claimed { changed: true });
    let holder_before = scenario
        .store()
        .get_org_integration(org.id, id_of(&holder))
        .expect("reads the holder");
    assert_eq!(holder_before.connection_state, "connected");
    assert_eq!(holder_before.configuration["phone"], phone);
    assert!(holder_before.pairing_rejection.is_none());

    let contender = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-contender", "phone": phone, "keep": "contender"}),
    );
    let contender_before = scenario
        .store()
        .get_org_integration(org.id, id_of(&contender))
        .expect("reads the contender");
    assert_eq!(contender_before.connection_state, "disconnected");

    let reconnected = scenario
        .store()
        .connect_integration_with_phone(org.id, id_of(&contender), phone)
        .expect("reconnects the contender");
    assert_eq!(
        reconnected,
        ClaimOutcome::InUse {
            holder_org: org.id,
            holder_integration: id_of(&holder),
            holder_agent: Some(agent.id),
            same_org: true,
        }
    );
    let contender_after = scenario
        .store()
        .get_org_integration(org.id, id_of(&contender))
        .expect("reads the contender");
    assert_eq!(contender_after.connection_state, "disconnected");
    assert_eq!(contender_after.configuration["phone"], phone);
    assert_eq!(contender_after.configuration["keep"], "contender");
    assert_eq!(
        contender_after.pairing_rejection,
        Some(PairingRejection::number_in_use(phone, NOW))
    );
    assert_eq!(contender_after.version, contender_before.version);

    let holder_after = scenario
        .store()
        .get_org_integration(org.id, id_of(&holder))
        .expect("reads the holder");
    assert_eq!(holder_after.connection_state, "connected");
    assert_eq!(holder_after.configuration, holder_before.configuration);
    assert_eq!(holder_after.version, holder_before.version);
    assert!(holder_after.pairing_rejection.is_none());
    assert_eq!(
        scenario
            .store()
            .phone_holder(phone, Some(id_of(&holder)))
            .expect("reads the holder"),
        None
    );
    assert_eq!(
        scenario.count(&format!(
            "SELECT count(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
        )),
        1
    );

    let replayed = scenario
        .store()
        .connect_integration_with_phone(org.id, id_of(&holder), phone)
        .expect("replays the holder");
    assert_eq!(replayed, ClaimOutcome::Claimed { changed: false });
    let holder_replayed = scenario
        .store()
        .get_org_integration(org.id, id_of(&holder))
        .expect("reads the holder");
    assert_eq!(holder_replayed.connection_state, "connected");
    assert_eq!(holder_replayed.configuration, holder_before.configuration);
    assert_eq!(holder_replayed.version, holder_before.version);
    assert!(holder_replayed.pairing_rejection.is_none());
    assert_eq!(
        scenario.count(&format!(
            "SELECT count(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
        )),
        1
    );
}

#[test]
fn concurrent_connects_leave_exactly_one_connected_holder() {
    let scenario = Scenario::new("connect-race");
    let org = scenario.org("connect-race");
    let agent = scenario.agent(org.id, "support");
    let first = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-first"}));
    let second = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-second"}));
    let phone = "5511900000016";

    let spawn_connect = |integration: IntegrationId| {
        let store = Arc::clone(&scenario.store);
        std::thread::spawn(move || {
            store
                .connect_integration_with_phone(org.id, integration, phone)
                .expect("connects the phone")
        })
    };
    let first_handle = spawn_connect(id_of(&first));
    let second_handle = spawn_connect(id_of(&second));
    let outcomes = [
        first_handle.join().expect("first thread"),
        second_handle.join().expect("second thread"),
    ];

    let claimed = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, ClaimOutcome::Claimed { changed: true }))
        .count();
    let in_use = outcomes
        .iter()
        .filter(|outcome| {
            matches!(
                outcome,
                ClaimOutcome::InUse {
                    same_org: true,
                    holder_agent: Some(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(claimed, 1, "{outcomes:?}");
    assert_eq!(in_use, 1, "{outcomes:?}");
    assert_eq!(
        scenario.count(&format!(
            "SELECT count(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
        )),
        1
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM integrations WHERE connection_state = 'connected'"),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT count(*) FROM integrations WHERE connection_state = 'disconnected' AND json_extract(config_json, '$.pairing_rejection.code') = 'number_in_use'"
        ),
        1
    );
}

#[test]
fn claim_without_digits_is_refused() {
    let scenario = Scenario::new("no-digits");
    let org = scenario.org("no-digits");
    let agent = scenario.agent(org.id, "support");
    let channel = scenario.channel(
        org.id,
        Some(agent.id),
        json!({
            "instance": "poph-no-digits",
            "keep": "value",
            "pairing_rejection": {"code": "number_in_use", "phone": "5511900000000", "at": 1}
        }),
    );
    for input in ["", "   ", "abc", "+ --"] {
        for outcome in [
            scenario
                .store()
                .claim_integration_phone(org.id, id_of(&channel), input),
            scenario
                .store()
                .connect_integration_with_phone(org.id, id_of(&channel), input),
        ] {
            match outcome.expect_err("empty digits are refused") {
                poph_store::StoreError::Domain(DomainError::Validation { field, reason }) => {
                    assert_eq!(field, "phone", "{input}");
                    assert!(!reason.is_empty(), "{input}");
                }
                other => panic!("expected phone validation for `{input}`, got {other:?}"),
            }
        }
    }
    let after = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    assert_eq!(after.configuration, channel.configuration);
    assert_eq!(after.pairing_rejection, channel.pairing_rejection);
    assert_eq!(after.connection_state, channel.connection_state);
    assert_eq!(after.version, channel.version);
}

#[test]
fn connect_without_observed_phone_rejects_the_retained_holder_number() {
    let scenario = Scenario::new("retained-in-use");
    let org = scenario.org("retained-in-use");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000017";
    let holder = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-holder", "keep": "holder"}),
    );
    assert_eq!(
        scenario
            .store()
            .connect_integration_with_phone(org.id, id_of(&holder), phone)
            .expect("connects the holder"),
        ClaimOutcome::Claimed { changed: true }
    );
    let holder_before = scenario
        .store()
        .get_org_integration(org.id, id_of(&holder))
        .expect("reads the holder");
    let contender = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-retained", "phone": phone, "keep": "value"}),
    );
    let contender_before = scenario
        .store()
        .get_org_integration(org.id, id_of(&contender))
        .expect("reads the contender");
    let token = scenario
        .store()
        .connection_token(org.id, id_of(&contender))
        .expect("reads the token")
        .expect("the contender has a token");

    let outcome = scenario
        .store()
        .connect_integration(org.id, id_of(&contender), token, None)
        .expect("connects the contender");

    assert_eq!(
        outcome,
        ConnectOutcome::Connected(Some(ClaimOutcome::InUse {
            holder_org: org.id,
            holder_integration: id_of(&holder),
            holder_agent: Some(agent.id),
            same_org: true,
        }))
    );
    let contender_after = scenario
        .store()
        .get_org_integration(org.id, id_of(&contender))
        .expect("reads the contender");
    assert_eq!(contender_after.connection_state, "disconnected");
    assert_eq!(
        contender_after.configuration["phone"],
        contender_before.configuration["phone"]
    );
    assert_eq!(contender_after.configuration["instance"], "poph-retained");
    assert_eq!(contender_after.configuration["keep"], "value");
    assert_eq!(
        contender_after.pairing_rejection,
        Some(PairingRejection::number_in_use(phone, NOW))
    );
    assert_eq!(contender_after.version, contender_before.version);
    let holder_after = scenario
        .store()
        .get_org_integration(org.id, id_of(&holder))
        .expect("reads the holder");
    assert_eq!(holder_after.connection_state, "connected");
    assert_eq!(holder_after.configuration, holder_before.configuration);
    assert_eq!(holder_after.version, holder_before.version);
    assert!(holder_after.pairing_rejection.is_none());
    assert_eq!(
        scenario.count(&format!(
            "SELECT count(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
        )),
        1
    );
}

#[test]
fn connect_without_observed_phone_connects_a_free_retained_number() {
    let scenario = Scenario::new("retained-free");
    let org = scenario.org("retained-free");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000018";
    let channel = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-retained", "phone": phone, "keep": "value"}),
    );
    let token = scenario
        .store()
        .connection_token(org.id, id_of(&channel))
        .expect("reads the token")
        .expect("the channel has a token");

    let outcome = scenario
        .store()
        .connect_integration(org.id, id_of(&channel), token, None)
        .expect("connects the channel");

    assert_eq!(
        outcome,
        ConnectOutcome::Connected(Some(ClaimOutcome::Claimed { changed: false }))
    );
    let after = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    assert_eq!(after.connection_state, "connected");
    assert_eq!(after.configuration["phone"], phone);
    assert_eq!(after.configuration["keep"], "value");
    assert!(after.pairing_rejection.is_none());
    assert_eq!(after.version, channel.version);
    let holder = scenario
        .store()
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the connected channel holds the number");
    assert_eq!(holder.integration, id_of(&channel));
}

#[test]
fn stale_connect_transition_is_discarded_without_claiming_the_phone() {
    let scenario = Scenario::new("stale-connect");
    let org = scenario.org("stale-connect");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000019";
    let channel = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-stale", "phone": phone, "keep": "value"}),
    );
    let before = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    let token = scenario
        .store()
        .connection_token(org.id, id_of(&channel))
        .expect("reads the token")
        .expect("the channel has a token");
    assert!(
        scenario
            .store()
            .set_integration_connection_state(org.id, id_of(&channel), "disconnected")
            .expect("writes a newer state")
    );

    let outcome = scenario
        .store()
        .connect_integration(org.id, id_of(&channel), token, None)
        .expect("runs the stale transition");

    assert_eq!(outcome, ConnectOutcome::Stale);
    let after = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    assert_eq!(after.connection_state, "disconnected");
    assert_eq!(after.configuration, before.configuration);
    assert_eq!(after.version, before.version);
    assert!(after.pairing_rejection.is_none());
    assert_eq!(
        scenario
            .store()
            .phone_holder(phone, None)
            .expect("reads the holder"),
        None
    );
    let other = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-other"}));
    assert_eq!(
        scenario
            .store()
            .connect_integration_with_phone(org.id, id_of(&other), phone)
            .expect("claims the phone"),
        ClaimOutcome::Claimed { changed: true }
    );
    let holder = scenario
        .store()
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the other channel holds the number");
    assert_eq!(holder.integration, id_of(&other));
}

#[test]
fn direct_connected_state_writes_are_refused() {
    let scenario = Scenario::new("direct-connected");
    let org = scenario.org("direct-connected");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000024";
    let channel = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"instance": "poph-direct", "phone": phone}),
    );

    let state_error = scenario
        .store()
        .set_integration_connection_state(org.id, id_of(&channel), "connected")
        .expect_err("a bare connected state write is refused");
    match state_error {
        poph_store::StoreError::Domain(DomainError::Validation { field, reason }) => {
            assert_eq!(field, "connection_state");
            assert!(!reason.is_empty());
        }
        other => panic!("expected connection_state validation, got {other:?}"),
    }
    let change_error = scenario
        .store()
        .update_integration(
            org.id,
            agent.id,
            id_of(&channel),
            IntegrationChange {
                version: channel.version,
                state: Some("connected"),
                configuration: Some(&json!({"phone": phone})),
                ..IntegrationChange::default()
            },
        )
        .expect_err("an update cannot promote to connected directly");
    match change_error {
        poph_store::StoreError::Domain(DomainError::Validation { field, .. }) => {
            assert_eq!(field, "connection_state");
        }
        other => panic!("expected connection_state validation, got {other:?}"),
    }
    let after = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads the channel");
    assert_eq!(after.connection_state, "disconnected");
    assert_eq!(after.configuration, channel.configuration);
    assert_eq!(after.version, channel.version);
}

#[test]
fn two_store_handles_connecting_the_same_phone_leave_one_holder() {
    let scenario = Scenario::new("two-store-race");
    let org = scenario.org("two-store-race");
    let agent = scenario.agent(org.id, "support");
    let first = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-first"}));
    let second = scenario.channel(org.id, Some(agent.id), json!({"instance": "poph-second"}));
    let phone = "5511900000025";
    let other_store = Arc::new(
        Store::open_at(
            &scenario.folder.join("harness.db"),
            &scenario.folder.join("rag.db"),
        )
        .expect("opens the second store handle"),
    );
    let first_store = Arc::clone(&scenario.store);
    let first_handle = std::thread::spawn(move || {
        first_store
            .connect_integration_with_phone(org.id, id_of(&first), phone)
            .expect("connects the first integration")
    });
    let second_handle = std::thread::spawn(move || {
        other_store
            .connect_integration_with_phone(org.id, id_of(&second), phone)
            .expect("connects the second integration")
    });
    let outcomes = [
        first_handle.join().expect("first thread"),
        second_handle.join().expect("second thread"),
    ];
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, ClaimOutcome::Claimed { changed: true }))
            .count(),
        1,
        "{outcomes:?}"
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, ClaimOutcome::InUse { same_org: true, .. }))
            .count(),
        1,
        "{outcomes:?}"
    );
    assert_eq!(
        scenario.count(&format!(
            "SELECT count(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
        )),
        1
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM integrations WHERE connection_state = 'connected'"),
        1
    );
}

#[test]
fn clear_pairing_rejection_is_scoped_by_org() {
    let scenario = Scenario::new("clear-scope");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent = scenario.agent(org_a.id, "support");
    let phone = "5511900000011";
    let holder = scenario.connected(
        org_a.id,
        Some(agent.id),
        phone,
        json!({"instance": "poph-holder"}),
    );
    let claimant = scenario.channel(
        org_a.id,
        Some(agent.id),
        json!({"instance": "poph-claimant", "keep": "value"}),
    );
    let outcome = scenario
        .store()
        .claim_integration_phone(org_a.id, id_of(&claimant), phone)
        .expect("claims the phone");
    assert!(matches!(
        outcome,
        ClaimOutcome::InUse { same_org: true, .. }
    ));
    assert!(
        scenario
            .config(org_a.id, id_of(&claimant))
            .get(PAIRING_REJECTION_FIELD)
            .is_some()
    );

    assert!(
        !scenario
            .store()
            .clear_pairing_rejection(org_b.id, id_of(&claimant))
            .expect("clears the rejection")
    );
    let untouched = scenario
        .store()
        .get_org_integration(org_a.id, id_of(&claimant))
        .expect("reads the claimant");
    assert!(untouched.pairing_rejection.is_some());
    assert_eq!(untouched.configuration["keep"], "value");

    assert!(
        scenario
            .store()
            .clear_pairing_rejection(org_a.id, id_of(&claimant))
            .expect("clears the rejection")
    );
    let cleared = scenario
        .store()
        .get_org_integration(org_a.id, id_of(&claimant))
        .expect("reads the claimant");
    assert!(cleared.pairing_rejection.is_none());
    assert!(cleared.configuration.get(PAIRING_REJECTION_FIELD).is_none());
    assert_eq!(cleared.configuration["keep"], "value");
    assert!(
        !scenario
            .store()
            .clear_pairing_rejection(org_a.id, id_of(&claimant))
            .expect("clears the rejection")
    );
    let holder_after = scenario
        .store()
        .get_org_integration(org_a.id, id_of(&holder))
        .expect("reads the holder");
    assert_eq!(holder_after.configuration, holder.configuration);
}

#[test]
fn no_assistant_anchor_holder_has_no_agent() {
    let scenario = Scenario::new("anchor");
    let org_holder = scenario.org("holder");
    let org_claimant = scenario.org("claimant");
    let agent = scenario.agent(org_claimant.id, "support");
    let phone = "5511900000010";
    let holder = scenario.connected(
        org_holder.id,
        None,
        phone,
        json!({"instance": "poph-anchor"}),
    );
    assert!(!holder.has_assistant);
    let claimant = scenario.channel(
        org_claimant.id,
        Some(agent.id),
        json!({"instance": "poph-claimant"}),
    );

    let outcome = scenario
        .store()
        .claim_integration_phone(org_claimant.id, id_of(&claimant), phone)
        .expect("claims the phone");

    assert_eq!(
        outcome,
        ClaimOutcome::InUse {
            holder_org: org_holder.id,
            holder_integration: id_of(&holder),
            holder_agent: None,
            same_org: false,
        }
    );
    assert_eq!(
        scenario
            .store()
            .phone_holder(phone, None)
            .expect("reads the holder"),
        Some(Holder {
            org: org_holder.id,
            integration: id_of(&holder),
            agent: None,
            agent_name: None,
        })
    );
}

#[test]
fn pairing_rejection_is_exposed_on_models_and_round_trips() {
    let scenario = Scenario::new("models");
    let org = scenario.org("models");
    let agent = scenario.agent(org.id, "support");
    let phone = "5511900000009";
    let rejection = PairingRejection::number_in_use(phone, NOW);
    assert_eq!(
        serde_json::to_value(&rejection).expect("serializes"),
        json!({"code": "number_in_use", "phone": phone, "at": NOW})
    );
    let parsed: PairingRejection =
        serde_json::from_value(json!({"code": "number_in_use", "phone": phone, "at": NOW}))
            .expect("deserializes");
    assert_eq!(parsed, rejection);
    let channel = scenario.channel(
        org.id,
        Some(agent.id),
        json!({
            "instance": "poph-models",
            "department_id": "0190f0e0-0000-7000-8000-000000000001",
            "pairing_rejection": rejection
        }),
    );
    assert_eq!(channel.pairing_rejection, Some(rejection.clone()));
    let admin = scenario
        .store()
        .get_integration(org.id, agent.id, id_of(&channel))
        .expect("reads the integration");
    assert_eq!(admin.pairing_rejection, Some(rejection.clone()));
    let whatsapp = scenario
        .store()
        .list_whatsapp_integrations()
        .expect("lists the WhatsApp integrations")
        .into_iter()
        .find(|row| row.id == id_of(&channel))
        .expect("finds the integration row");
    assert_eq!(whatsapp.pairing_rejection, Some(rejection.clone()));
    let channel_view = scenario
        .store()
        .channel_integration(org.id, id_of(&channel))
        .expect("reads the channel integration")
        .expect("the channel exists");
    assert_eq!(channel_view.pairing_rejection, Some(rejection));
    let department: DepartmentId = "0190f0e0-0000-7000-8000-000000000001"
        .parse()
        .expect("department id");
    assert_eq!(channel_view.department_id, Some(department));

    let broken = scenario.channel(
        org.id,
        Some(agent.id),
        json!({"pairing_rejection": {"code": 7}}),
    );
    assert!(broken.pairing_rejection.is_none());
}
