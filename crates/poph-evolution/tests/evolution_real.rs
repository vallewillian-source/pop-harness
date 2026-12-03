use std::time::{Duration, SystemTime, UNIX_EPOCH};

use poph_evolution::{ConfigEvolution, EvolutionClient, EvolutionError};
use poph_types::Secret;

fn configure(url: &str, chave: &str, instancia: &str) -> EvolutionClient {
    EvolutionClient::new(
        ConfigEvolution::new(url, instancia, Secret::new(chave.to_owned()))
            .expect("configuration")
            .with_timeout(Duration::from_secs(20)),
    )
    .expect("client")
}

#[tokio::test]
#[ignore = "needs the isolated Evolution in the environment (POPH_EVOLUTION_REAL_URL/_KEY)"]
async fn instance_cycle_without_number_against_the_real_evolution() {
    let url = std::env::var("POPH_EVOLUTION_REAL_URL").expect("POPH_EVOLUTION_REAL_URL");
    let chave = std::env::var("POPH_EVOLUTION_REAL_KEY").expect("POPH_EVOLUTION_REAL_KEY");
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let instancia = format!("poph-test-client-{now_secs}");
    let client = configure(&url, &chave, &instancia);

    let bad_client = configure(&url, "deliberately-wrong-key", &instancia);
    let error = bad_client.list_instances().await.expect_err("wrong key");
    assert!(
        matches!(
            error,
            EvolutionError::Response {
                status: 401 | 403,
                ..
            }
        ),
        "unexpected error: {error:?}"
    );
    assert!(!format!("{error} {error:?}").contains("deliberately-wrong-key"));

    client.create_instance().await.expect("create instance");
    let verification: Result<(), String> = async {
        let pairing = client
            .connect(None)
            .await
            .map_err(|e| format!("connect without a number: {e}"))?;
        if !pairing
            .qr_base64
            .as_deref()
            .is_some_and(|qr| qr.starts_with("data:image"))
        {
            return Err("no QR image".to_owned());
        }
        if pairing.pairing_code.is_some() {
            return Err("pairing code came without a number".to_owned());
        }
        let estado = client
            .connection_state()
            .await
            .map_err(|e| format!("state: {e}"))?;
        if estado == "open" {
            return Err("an instance without a device cannot be open".to_owned());
        }
        let instances = client
            .list_instances()
            .await
            .map_err(|e| format!("list: {e}"))?;
        if !instances.to_string().contains(&instancia) {
            return Err("the instance did not appear in the list".to_owned());
        }
        println!("estado={estado}");
        Ok(())
    }
    .await;
    let deleted = client.delete().await;
    verification.expect("verification against the real Evolution");
    deleted.expect("delete the test instance");
}
