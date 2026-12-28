use super::same_markup;
use super::{apply_translation, validate_translation};
use crate::Cue;

#[test]
fn checks_html_and_ass_markup_in_order() {
    assert!(same_markup(r"{\an8}<i>Hello</i>", r"{\an8}<i>你好</i>"));
    assert!(!same_markup(r"{\an8}<i>Hello</i>", r"<i>{\an8}你好</i>"));
    assert!(!same_markup(r"{\an8}Hello", r"{\an9}你好"));
    assert!(!same_markup("<i>Hello</i>", "你好"));
}

#[test]
fn translation_preserves_text_boundaries_timestamps_and_context() {
    let source = ["<i>hello</i>".to_string()];
    assert!(validate_translation(&source, &[]).is_err());
    for line in ["", "hello", "<i>line\nnew</i>"] {
        assert!(validate_translation(&source, &[line.into()]).is_err());
    }
    assert!(validate_translation(&source, &["<i>你好</i>".into()]).is_ok());
    let mut cues: Vec<_> = (0..5)
        .map(|i| Cue {
            start: i,
            end: i + 1,
            text: i.to_string(),
        })
        .collect();
    let mut previous = vec![];
    apply_translation(
        &mut cues[..4],
        (0..4).map(|i| format!("译{i}")).collect(),
        &mut previous,
    );
    apply_translation(&mut cues[4..], vec!["译4".into()], &mut previous);
    assert_eq!(
        previous,
        [2, 3, 4].map(|i| (i.to_string(), format!("译{i}")))
    );
    assert_eq!((cues[4].start, cues[4].end), (4, 5));
}
