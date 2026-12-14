use std::path::PathBuf;
use std::sync::Arc;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::metrics::MetricsMemory;
use poph_agent::products::{NAME_TOOL, ProductParameters};
use poph_agent::turn::{ToolContext, ToolRegistry, UseTools, offered};
use poph_agent::{ProductCatalog, ProductSearcher, SearchProduct};
use poph_rag::{Embedder, FakeEmbedder, Index, IndexConfig};
use poph_store::{
    NewAgent, NewCategory, NewOrg, NewProduct, Product, ProductChange, Status, Store,
};
use poph_types::{AgentId, ConversationId, OrgId, ProductCategoryId, PromptLocale, TurnId};

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    category: ProductCategoryId,
    catalog: Arc<ProductCatalog>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-produtos-{label}-{}-{}",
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
        let category = store
            .categories()
            .create(
                org,
                NewCategory {
                    name: "Pragas urbanas".to_owned(),
                    description: String::new(),
                },
            )
            .expect("cria a categoria")
            .id;
        let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
        let (index, _) = Index::open(store.rag_path(), embedder, IndexConfig::default())
            .expect("opens the index");
        let catalog = ProductCatalog::new(Arc::clone(&store), Arc::new(index));
        Self {
            folder,
            store,
            org,
            agent,
            category,
            catalog,
        }
    }

    fn new_category(&self, name: &str) -> ProductCategoryId {
        self.store
            .categories()
            .create(
                self.org,
                NewCategory {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("cria a categoria")
            .id
    }

    fn create_product(
        &self,
        category: ProductCategoryId,
        name: &str,
        aliases: &[&str],
        price_text: &str,
        cents: i64,
    ) -> Product {
        self.store
            .products()
            .create(
                self.org,
                NewProduct {
                    category_id: Some(category),
                    name: name.to_owned(),
                    aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
                    description: format!("Service from {name} with a warranty."),
                    price_text: price_text.to_owned(),
                    price_cents: cents,
                    unit: "por visita".to_owned(),
                    conditions: "Payment in up to 3 instalments".to_owned(),
                    ..NewProduct::default()
                },
            )
            .expect("cria o produto")
    }

    async fn synchronise(&self) {
        self.catalog
            .synchronise_agent(self.org, self.agent)
            .await
            .expect("synchronises the index");
    }

    async fn search(&self, term: &str) -> Vec<poph_agent::FoundProduct> {
        let catalog: Arc<dyn ProductSearcher> =
            Arc::clone(&self.catalog) as Arc<dyn ProductSearcher>;
        catalog
            .search(
                self.org,
                self.agent,
                term.to_owned(),
                None,
                ProductParameters {
                    top_k: 3,
                    cutoff: 0.0,
                },
            )
            .await
            .expect("busca produtos")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn context(scenario: &Scenario, usage: Arc<UseTools>) -> ToolContext {
    ToolContext {
        org: scenario.org,
        conversation: ConversationId::generate(),
        agent: scenario.agent,
        turn: TurnId::generate(),
        locale: PromptLocale::En,
        usage,
    }
}

#[tokio::test]
async fn tool_respects_d04_returns_price_record() {
    let scenario = Scenario::new("d04");
    let product = scenario.create_product(
        scenario.category,
        "Cockroach disinfestation",
        &["baratas", "barata"],
        "R$ 320,00",
        32_000,
    );
    scenario.synchronise().await;

    let config = Arc::new(ConfigHot::new(
        Arc::clone(&scenario.store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    ));
    let catalog: Arc<dyn ProductSearcher> =
        Arc::clone(&scenario.catalog) as Arc<dyn ProductSearcher>;
    let registration = SearchProduct::registration(Arc::clone(&config), catalog);
    assert_eq!(registration.names(), vec![NAME_TOOL.to_owned()]);

    assert!(
        offered(&registration, &[], PromptLocale::En).is_empty(),
        "D-04: without the enabling, the tool is not offered"
    );
    let enabled = offered(&registration, &[NAME_TOOL.to_owned()], PromptLocale::En);
    assert_eq!(enabled.len(), 1);
    assert_eq!(enabled[0].name, NAME_TOOL);

    let tool = registration.tool(NAME_TOOL).expect("existe");
    let usage = UseTools::new();
    let response = tool
        .run(
            context(&scenario, Arc::clone(&usage)),
            serde_json::json!({"termo": "baratas"}),
        )
        .await
        .expect("a ferramenta executa");
    assert!(response.contains(&product.id.to_string()), "{response}");
    assert!(response.contains("R$ 320,00"), "{response}");
    assert!(response.contains("32000 cents"), "{response}");
    assert!(response.contains("<found_products>"), "{response}");

    let used = usage.products();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].product, product.id);
    assert_eq!(used[0].price_cents, 32_000);

    let without_argument = tool
        .run(context(&scenario, usage), serde_json::json!({}))
        .await;
    assert!(
        without_argument.is_err(),
        "an empty term returns an error to the model"
    );
}

#[tokio::test]
async fn product_inactive_or_archived_leaves_search_tool() {
    let scenario = Scenario::new("inativo");
    let product = scenario.create_product(
        scenario.category,
        "Termite disinfestation",
        &["cupins"],
        "R$ 450,00",
        45_000,
    );
    scenario.synchronise().await;
    assert_eq!(scenario.search("cupins").await.len(), 1);

    let current = scenario
        .store
        .products()
        .get(scenario.org, product.id)
        .expect("reads the product");
    scenario
        .store
        .products()
        .update(
            scenario.org,
            product.id,
            current.version,
            ProductChange {
                status: Some(Status::Inactive),
                ..ProductChange::default()
            },
        )
        .expect("inativa o produto");
    scenario.synchronise().await;
    assert!(
        scenario.search("cupins").await.is_empty(),
        "an inactive product does not come back from the search"
    );

    let current = scenario
        .store
        .products()
        .get(scenario.org, product.id)
        .expect("reads the product");
    scenario
        .store
        .products()
        .update(
            scenario.org,
            product.id,
            current.version,
            ProductChange {
                status: Some(Status::Archived),
                ..ProductChange::default()
            },
        )
        .expect("arquiva o produto");
    scenario.synchronise().await;
    assert!(scenario.search("cupins").await.is_empty());
}

#[tokio::test]
async fn change_price_appears_reply_next_without_reindex() {
    let scenario = Scenario::new("preco");
    let product = scenario.create_product(
        scenario.category,
        "Rodent control",
        &["ratos", "ratazanas"],
        "R$ 250,00",
        25_000,
    );
    scenario.synchronise().await;

    let before = scenario
        .catalog
        .index()
        .indexed_products(scenario.org, scenario.agent)
        .expect("hashes");
    assert_eq!(scenario.search("ratos").await[0].price_cents, 25_000);

    let current = scenario
        .store
        .products()
        .get(scenario.org, product.id)
        .expect("reads the product");
    scenario
        .store
        .products()
        .update(
            scenario.org,
            product.id,
            current.version,
            ProductChange {
                price_text: Some("R$ 279,90".to_owned()),
                price_cents: Some(27_990),
                ..ProductChange::default()
            },
        )
        .expect("changes the price");

    let findings = scenario.search("ratos").await;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].price_cents, 27_990);
    assert_eq!(findings[0].price_text, "R$ 279,90");
    assert_eq!(
        before,
        scenario
            .catalog
            .index()
            .indexed_products(scenario.org, scenario.agent)
            .expect("hashes"),
        "changing the price does not touch the index"
    );
}

#[tokio::test]
async fn price_zero_cents_leave_exact() {
    let scenario = Scenario::new("precos");
    scenario.create_product(
        scenario.category,
        "Assessment visit",
        &["assessment", "visita"],
        "",
        0,
    );
    scenario.create_product(
        scenario.category,
        "Desentupimento de pia",
        &["ralo entupido"],
        "",
        12_345,
    );
    scenario.synchronise().await;

    let gratis = scenario.search("assessment visit").await;
    assert_eq!(gratis[0].price_cents, 0);
    assert_eq!(gratis[0].price_text, "R$ 0,00");

    let with_cents = scenario.search("ralo entupido").await;
    assert_eq!(with_cents[0].price_cents, 12_345);
    assert_eq!(with_cents[0].price_text, "R$ 123,45");
}

#[tokio::test]
async fn search_read_not_cross_org() {
    let scenario = Scenario::new("orgs");
    let product = scenario.create_product(
        scenario.category,
        "Ant disinfestation",
        &["formigas"],
        "R$ 190,00",
        19_000,
    );
    scenario.synchronise().await;

    let other = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "Other org".to_owned(),
            slug: format!("other-{}", AgentId::generate()),
            config_json: "{}".to_owned(),
        })
        .expect("creates the other org")
        .id;
    let other_agent = scenario
        .store
        .agents()
        .create(
            other,
            NewAgent {
                name: "Attendant from the other".to_owned(),
                slug: format!("other-{}", AgentId::generate()),
                ..NewAgent::default()
            },
        )
        .expect("creates the other agent")
        .id;
    scenario
        .catalog
        .synchronise_agent(other, other_agent)
        .await
        .expect("synchronises the other org");

    let catalog: Arc<dyn ProductSearcher> =
        Arc::clone(&scenario.catalog) as Arc<dyn ProductSearcher>;
    let findings = catalog
        .search(
            other,
            other_agent,
            "formigas".to_owned(),
            None,
            ProductParameters {
                top_k: 5,
                cutoff: 0.0,
            },
        )
        .await
        .expect("search in the other org");
    assert!(
        findings.is_empty(),
        "a product from another org does not appear"
    );

    assert!(
        scenario.store.products().get(other, product.id).is_err(),
        "getting with the wrong org does not return the product"
    );
    assert!(
        scenario
            .store
            .products()
            .active_by_ids(other, &[product.id])
            .expect("reads by ids")
            .is_empty(),
        "a batch read with the wrong org returns nothing"
    );
}

#[tokio::test]
async fn filter_by_category_linked() {
    let scenario = Scenario::new("categorias");
    let pragas = scenario.category;
    let hidraulica = scenario.new_category("Plumbing");
    let cheap = scenario.create_product(
        pragas,
        "Cockroach disinfestation",
        &["baratas"],
        "R$ 320,00",
        32_000,
    );
    let pia = scenario.create_product(
        hidraulica,
        "Desentupimento de pia",
        &["pia entupida", "ralo"],
        "R$ 180,00",
        18_000,
    );
    scenario.synchronise().await;

    assert_eq!(scenario.search("baratas").await[0].product, cheap.id);
    assert_eq!(scenario.search("ralo").await[0].product, pia.id);

    let agent = scenario
        .store
        .agents()
        .get(scenario.org, scenario.agent)
        .expect("reads the agent");
    scenario
        .store
        .agents()
        .define_categories(scenario.org, scenario.agent, agent.version, &[pragas])
        .expect("vincula a categoria");
    scenario.synchronise().await;

    let findings = scenario.search("baratas").await;
    assert_eq!(findings.len(), 1, "only the product of the linked category");
    assert_eq!(findings[0].product, cheap.id);
    assert!(
        scenario
            .search("ralo")
            .await
            .iter()
            .all(|finding| finding.product != pia.id),
        "a product of an unlinked category leaves the search"
    );

    let catalog: Arc<dyn ProductSearcher> =
        Arc::clone(&scenario.catalog) as Arc<dyn ProductSearcher>;
    let filtered = catalog
        .search(
            scenario.org,
            scenario.agent,
            "baratas".to_owned(),
            Some("pragas urbanas".to_owned()),
            ProductParameters {
                top_k: 3,
                cutoff: 0.0,
            },
        )
        .await
        .expect("search with a filter");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].product, cheap.id);

    let negado = catalog
        .search(
            scenario.org,
            scenario.agent,
            "pia".to_owned(),
            Some("plumbing".to_owned()),
            ProductParameters {
                top_k: 3,
                cutoff: 0.0,
            },
        )
        .await;
    assert!(negado.is_err(), "a category outside the link is refused");

    assert!(scenario.store.products().get(scenario.org, pia.id).is_ok());
}
