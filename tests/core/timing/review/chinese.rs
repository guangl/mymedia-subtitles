use super::{BUDGET, Chinese};
use crate::timing::{
    Alignment,
    tests::{chinese_dialogue, inspection::Film},
};

#[tokio::test]
async fn exhausted_budget_prevents_additional_window_decodes() {
    let mut review = Chinese {
        spent: BUDGET,
        ..Default::default()
    };
    let (lines, _) = chinese_dialogue();
    assert_eq!(
        review.verify(&Film::new(232.), &lines).await,
        Some(Alignment::Inconclusive)
    );
    assert!(review.attempted.is_empty());
}
