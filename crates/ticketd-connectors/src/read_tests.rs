use super::reads::{CallOutcome, CallState, READ_PAGE_CHARS};

#[test]
fn a_read_can_be_paged_without_splitting_unicode_or_losing_its_id() {
    let id = uuid::Uuid::new_v4();
    let answer = format!("{}é😀", "a".repeat(READ_PAGE_CHARS - 1));
    let outcome = CallOutcome::made(id, answer.clone(), None);
    let first = outcome.page(0);
    assert_eq!(first.id, id);
    assert_eq!(first.state, CallState::Made);
    assert_eq!(first.more, Some(READ_PAGE_CHARS));
    assert!(first.answer.unwrap().ends_with('é'));
    let last = outcome.page(first.more.unwrap());
    assert_eq!(last.id, id);
    assert_eq!(last.more, None);
    assert_eq!(last.answer.as_deref(), Some("😀"));
}
