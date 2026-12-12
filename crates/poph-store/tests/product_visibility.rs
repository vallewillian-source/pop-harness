use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{NewAgent, NewCategory, NewOrg, NewProduct, Store};

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-store-visibility-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        Self {
            folder,
            store: Some(store),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("database open")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn product(
    store: &Store,
    org: poph_types::OrgId,
    category: poph_types::ProductCategoryId,
    name: &str,
) {
    store
        .products()
        .create(
            org,
            NewProduct {
                category_id: Some(category),
                name: name.to_owned(),
                slug: None,
                aliases: Vec::new(),
                description: String::new(),
                price_text: "10".to_owned(),
                price_cents: 1000,
                unit: "unit".to_owned(),
                includes: String::new(),
                exclui: String::new(),
                conditions: String::new(),
                tags: Vec::new(),
            },
        )
        .expect("creates the product");
}

#[test]
fn no_category_row_means_every_category_is_visible_to_the_agent() {
    let scenario = Scenario::new("all-visible");
    let store = scenario.store();
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Visibility org".to_owned(),
            slug: "visibility-org".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org");
    let first = store
        .categories()
        .create(
            org.id,
            NewCategory {
                name: "First".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the first category");
    let second = store
        .categories()
        .create(
            org.id,
            NewCategory {
                name: "Second".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the second category");
    product(store, org.id, first.id, "Alpha");
    product(store, org.id, second.id, "Beta");

    let agent = store
        .agents()
        .create(
            org.id,
            NewAgent {
                name: "Visible agent".to_owned(),
                slug: "visible-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent");

    assert_eq!(
        store
            .products()
            .categories_visible(org.id, agent.id)
            .expect("reads the visible categories"),
        None
    );
    let visible = store
        .products()
        .agent_visible(org.id, agent.id)
        .expect("lists the visible products");
    let names: Vec<&str> = visible.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha", "Beta"]);

    let narrowed = store
        .agents()
        .create(
            org.id,
            NewAgent {
                name: "Narrow agent".to_owned(),
                slug: "narrow-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the narrowed agent");
    store
        .agents()
        .define_categories(org.id, narrowed.id, narrowed.version, &[first.id])
        .expect("links only the first category");
    let visible = store
        .products()
        .agent_visible(org.id, narrowed.id)
        .expect("lists the narrowed products");
    let names: Vec<&str> = visible.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha"]);
}
