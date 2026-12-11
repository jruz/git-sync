use crate::{core::init, utils::output::Output};

#[tracing::instrument]
pub async fn run(js: bool) -> Output {
    match init::run(js).await {
        Ok(()) => Output {
            success: true,
            text: "created git-sync.toml\n".to_owned(),
        },
        Err(error) => Output {
            success: false,
            text: format!("initialization failed: {error}\n"),
        },
    }
}
