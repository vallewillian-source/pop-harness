use std::path::PathBuf;
use std::sync::Arc;

use poph_agent::base_knowledge::{NAME_TOOL, SearchParameters};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::metrics::MetricsMemory;
use poph_agent::turn::{ToolContext, ToolRegistry, UseTools, offered};
use poph_agent::{KnowledgeBase, KnowledgeSearcher, QueryKnowledge};
use poph_rag::{Embedder, FakeEmbedder, Index, IndexConfig};
use poph_store::{
    KnowledgeGroupChange, KnowledgeItemChange, NewAgent, NewKnowledgeGroup, NewKnowledgeItem,
    NewOrg, Status, Store,
};
use poph_types::{
    AgentId, ConversationId, KnowledgeGroupId, KnowledgeItemId, OrgId, PromptLocale, TurnId,
};

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    group: KnowledgeGroupId,
    base: Arc<KnowledgeBase>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-base-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("cria a pasta");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("abre o banco"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}", AgentId::generate()),
                config_json: "{}".to_owned(),
            })
            .expect("cria a org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Atendente {label}"),
                    slug: format!("atendente-{label}"),
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente")
            .id;
        let group = store
            .knowledge()
            .create_group(
                org,
                NewKnowledgeGroup {
                    name: "Policies".to_owned(),
                    description: String::new(),
                },
            )
            .expect("cria o grupo")
            .id;
        store
            .knowledge()
            .link_agent(org, agent, group)
            .expect("links the group to the agent");
        let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
        let (index, _) = Index::open(store.rag_path(), embedder, IndexConfig::default())
            .expect("opens the index");
        let base = KnowledgeBase::new(Arc::clone(&store), Arc::new(index));
        Self {
            folder,
            store,
            org,
            agent,
            group,
            base,
        }
    }

    fn create_item(&self, title: &str, content: &str) -> KnowledgeItemId {
        self.store
            .knowledge()
            .create_item(
                self.org,
                NewKnowledgeItem {
                    group_id: self.group,
                    title: title.to_owned(),
                    content: content.to_owned(),
                    tags: Vec::new(),
                    position: 0,
                },
            )
            .expect("cria o item")
            .id
    }

    async fn synchronise(&self) {
        self.base
            .synchronise_agent(self.org, self.agent)
            .await
            .expect("synchronises the index");
    }

    async fn search(&self, query: &str, cutoff: f32) -> Vec<poph_agent::RecoveredPassage> {
        self.base
            .search(
                self.org,
                self.agent,
                query.to_owned(),
                SearchParameters { top_k: 3, cutoff },
            )
            .await
            .expect("busca")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[tokio::test]
async fn index_tracks_create_edit_delete() {
    let scenario = Scenario::new("ciclo");
    let item = scenario.create_item(
        "Scheduling deadline",
        "The deadline to schedule the disinfestation is 48 business hours.",
    );
    scenario.synchronise().await;

    let findings = scenario
        .search("scheduling deadline disinfestation", 0.0)
        .await;
    assert_eq!(findings.len(), 1, "the new item enters the index");
    assert_eq!(findings[0].title, "Scheduling deadline");
    assert_eq!(findings[0].group, "Policies");
    assert_eq!(findings[0].item, item);

    let version = scenario
        .store
        .knowledge()
        .get_item(scenario.org, item)
        .expect("reads the item")
        .version;
    scenario
        .store
        .knowledge()
        .update_item(
            scenario.org,
            item,
            version,
            KnowledgeItemChange {
                content: Some("Scheduling is now immediate through the app.".to_owned()),
                ..KnowledgeItemChange::default()
            },
        )
        .expect("edita o item");
    scenario.synchronise().await;
    let new = scenario.search("scheduling app immediate", 0.0).await;
    assert_eq!(new.len(), 1);
    assert!(new[0].text.contains("app"));
    let old = scenario.search("Xilofone quartzo vulcanico", 0.0).await;
    assert!(old.is_empty() || !old[0].text.contains("48 business hours"));

    scenario
        .store
        .knowledge()
        .delete_item(scenario.org, item)
        .expect("apaga o item");
    scenario.synchronise().await;
    assert!(
        scenario.search("scheduling app", 0.0).await.is_empty(),
        "a deleted item does not come back from the search"
    );
}

#[tokio::test]
async fn query_base_respects_list_enabled_returns_source() {
    let scenario = Scenario::new("ferramenta");
    scenario.create_item(
        "Served region",
        "We serve the Sao Paulo metropolitan region and the ABC region.",
    );
    scenario.synchronise().await;

    let config = Arc::new(ConfigHot::new(
        Arc::clone(&scenario.store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    ));
    let lookup: Arc<dyn KnowledgeSearcher> =
        Arc::clone(&scenario.base) as Arc<dyn KnowledgeSearcher>;
    let registration = QueryKnowledge::registration(Arc::clone(&config), lookup);
    assert_eq!(registration.names(), vec![NAME_TOOL.to_owned()]);

    let disabled = offered(&registration, &[], PromptLocale::En);
    assert!(
        disabled.is_empty(),
        "without the enabling, it is not offered"
    );
    let enabled = offered(&registration, &[NAME_TOOL.to_owned()], PromptLocale::En);
    assert_eq!(enabled.len(), 1);

    let tool = registration.tool(NAME_TOOL).expect("existe");
    let context = ToolContext {
        org: scenario.org,
        conversation: ConversationId::generate(),
        agent: scenario.agent,
        turn: TurnId::generate(),
        locale: PromptLocale::En,
        usage: UseTools::new(),
    };
    let response = tool
        .run(
            context.clone(),
            serde_json::json!({"consulta": "do you serve the ABC region?"}),
        )
        .await
        .expect("a ferramenta executa");
    assert!(response.contains("source: Served region"), "{response}");
    assert!(response.contains("group: Policies"), "{response}");
    assert!(response.contains("ABC region"), "{response}");

    let without_argument = tool.run(context, serde_json::json!({})).await;
    assert!(
        without_argument.is_err(),
        "an empty query returns an error to the model"
    );
}

#[tokio::test]
async fn cutoff_blocks_chunk_without_relation() {
    let scenario = Scenario::new("corte");
    scenario.create_item(
        "Scheduling deadline",
        "The deadline to schedule the disinfestation is 48 business hours.",
    );
    scenario.synchronise().await;
    let without_cutoff = scenario.search("Xilofone quartzo vulcanico", 0.0).await;
    assert!(
        !without_cutoff.is_empty(),
        "without a cutoff, the top-k always returns"
    );
    let with_cutoff = scenario.search("Xilofone quartzo vulcanico", 0.4).await;
    assert!(
        with_cutoff.is_empty(),
        "with a cutoff, the unrelated passage is not injected: {with_cutoff:?}"
    );
}

#[tokio::test]
async fn search_does_not_cross_org() {
    let scenario = Scenario::new("orgs");
    scenario.create_item(
        "Internal code",
        "The client internal code is turquoise blue.",
    );
    scenario.synchronise().await;
    let other_org = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "Other".to_owned(),
            slug: format!("other-{}", AgentId::generate()),
            config_json: "{}".to_owned(),
        })
        .expect("creates the other org")
        .id;
    let findings = scenario
        .base
        .search(
            other_org,
            scenario.agent,
            "internal code turquoise blue".to_owned(),
            SearchParameters::default(),
        )
        .await
        .expect("busca");
    assert!(
        findings.is_empty(),
        "a passage from another org does not appear"
    );
}

#[tokio::test]
async fn limit_thousand_characters_validated_with_error_clear() {
    let scenario = Scenario::new("limite");
    let mil = "a".repeat(1000);
    let item = scenario.create_item("Item no limite", &mil);
    assert_eq!(
        scenario
            .store
            .knowledge()
            .get_item(scenario.org, item)
            .expect("reads")
            .content
            .chars()
            .count(),
        1000
    );

    let error = scenario
        .store
        .knowledge()
        .create_item(
            scenario.org,
            NewKnowledgeItem {
                group_id: scenario.group,
                title: "Item acima do limite".to_owned(),
                content: "a".repeat(1001),
                tags: Vec::new(),
                position: 0,
            },
        )
        .expect_err("1001 characters are refused");
    let text = error.to_string();
    assert!(
        text.contains("1000") && text.contains("1001"),
        "mensagem precisa dizer o limite e o tamanho: {text}"
    );
}

#[tokio::test]
async fn item_group_inactive_leave_index() {
    let scenario = Scenario::new("inativo");
    let item = scenario.create_item(
        "Scheduling deadline",
        "The deadline to schedule the disinfestation is 48 business hours.",
    );
    scenario.synchronise().await;
    assert!(!scenario.search("scheduling deadline", 0.0).await.is_empty());

    let version = scenario
        .store
        .knowledge()
        .get_item(scenario.org, item)
        .expect("reads")
        .version;
    scenario
        .store
        .knowledge()
        .update_item(
            scenario.org,
            item,
            version,
            KnowledgeItemChange {
                status: Some(Status::Inactive),
                ..KnowledgeItemChange::default()
            },
        )
        .expect("inativa o item");
    scenario.synchronise().await;
    assert!(
        scenario.search("scheduling deadline", 0.0).await.is_empty(),
        "an inactive item leaves the index"
    );

    let version = scenario
        .store
        .knowledge()
        .get_item(scenario.org, item)
        .expect("reads")
        .version;
    scenario
        .store
        .knowledge()
        .update_item(
            scenario.org,
            item,
            version,
            KnowledgeItemChange {
                status: Some(Status::Active),
                ..KnowledgeItemChange::default()
            },
        )
        .expect("reativa o item");
    let version = scenario
        .store
        .knowledge()
        .get_group(scenario.org, scenario.group)
        .expect("reads the group")
        .version;
    scenario
        .store
        .knowledge()
        .update_group(
            scenario.org,
            scenario.group,
            version,
            KnowledgeGroupChange {
                status: Some(Status::Inactive),
                ..KnowledgeGroupChange::default()
            },
        )
        .expect("inativa o grupo");
    scenario.synchronise().await;
    assert!(
        scenario.search("scheduling deadline", 0.0).await.is_empty(),
        "an inactive group takes the items out of the index"
    );

    let items = scenario
        .store
        .knowledge()
        .agent_items(scenario.org, scenario.agent)
        .expect("lista");
    assert!(items.is_empty());
}

#[tokio::test]
async fn search_filters_eligibility_same_with_index_outdated() {
    struct Failure(poph_rag::FakeEmbedder);
    impl Embedder for Failure {
        fn identity(&self) -> &poph_rag::ModelIdentity {
            self.0.identity()
        }
        fn embed_batch<'a>(&'a self, _: &'a [String]) -> poph_rag::BatchFuture<'a> {
            Box::pin(async { Err(poph_rag::RagError::Inference("falha simulada".into())) })
        }
    }
    let c = Scenario::new("elegibilidade");
    for text in [
        "prazo entrega um",
        "prazo entrega dois",
        "prazo entrega tres",
    ] {
        c.create_item(text, text);
    }
    c.synchronise().await;
    let before = c.search("delivery deadline", 0.0).await;
    assert_eq!(before.len(), 3);
    assert_eq!(
        before,
        c.search("delivery deadline", 0.0).await,
        "top-3 permanece igual"
    );
    let group = c.store.knowledge().get_group(c.org, c.group).unwrap();
    c.store
        .knowledge()
        .update_group(
            c.org,
            c.group,
            group.version,
            KnowledgeGroupChange {
                status: Some(Status::Inactive),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        c.search("delivery deadline", 0.0).await.is_empty(),
        "grupo inativo"
    );
    let group = c.store.knowledge().get_group(c.org, c.group).unwrap();
    c.store
        .knowledge()
        .update_group(
            c.org,
            c.group,
            group.version,
            KnowledgeGroupChange {
                status: Some(Status::Active),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(before, c.search("delivery deadline", 0.0).await);
    let agent = c.store.agents().get(c.org, c.agent).unwrap();
    let agent = c
        .store
        .agents()
        .update(
            c.org,
            c.agent,
            agent.version,
            poph_store::AgentChange {
                status: Some(Status::Inactive),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        c.search("delivery deadline", 0.0).await.is_empty(),
        "agente inativo"
    );
    c.store
        .agents()
        .update(
            c.org,
            c.agent,
            agent.version,
            poph_store::AgentChange {
                status: Some(Status::Active),
                ..Default::default()
            },
        )
        .unwrap();
    c.store
        .knowledge()
        .unlink_agent(c.org, c.agent, c.group)
        .unwrap();
    assert!(
        c.search("delivery deadline", 0.0).await.is_empty(),
        "grupo desvinculado"
    );
    let new = c
        .store
        .knowledge()
        .create_group(
            c.org,
            NewKnowledgeGroup {
                name: "Novo".into(),
                description: String::new(),
            },
        )
        .unwrap();
    c.store
        .knowledge()
        .link_agent(c.org, c.agent, new.id)
        .unwrap();
    c.store
        .knowledge()
        .create_item(
            c.org,
            NewKnowledgeItem {
                group_id: new.id,
                title: "prazo novo".into(),
                content: "prazo entrega novo".into(),
                tags: vec![],
                position: 0,
            },
        )
        .unwrap();
    let (index, _) = Index::open(
        c.store.rag_path(),
        Arc::new(Failure(FakeEmbedder::new())),
        IndexConfig::default(),
    )
    .unwrap();
    let failure = KnowledgeBase::new(Arc::clone(&c.store), Arc::new(index));
    assert!(failure.synchronise_agent(c.org, c.agent).await.is_err());
    assert!(
        c.search("delivery deadline", 0.0).await.is_empty(),
        "a reindex failure does not reveal an unlinked base"
    );
}
