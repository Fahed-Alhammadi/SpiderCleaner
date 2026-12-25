//! The polkit action file is data that decides who may become root. These tests keep it from
//! getting weaker by a careless edit.

use spidercleaner_adapter_linux::ToolPaths;

const POLICY: &str = include_str!("../polkit/io.spidercleaner.desktop.policy");

/// The text between `<tag>` and `</tag>`, for every such element.
fn elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    xml.split(&open)
        .skip(1)
        .filter_map(|rest| rest.split(&close).next())
        .collect()
}

/// The file without its comment, so words in the explanation do not count.
fn rules() -> String {
    let start = POLICY.find("<!--").unwrap();
    let end = POLICY.find("-->").unwrap() + 3;
    format!("{}{}", &POLICY[..start], &POLICY[end..])
}

#[test]
fn an_administrator_types_a_password_every_time() {
    let rules = rules();
    for tag in ["allow_any", "allow_inactive", "allow_active"] {
        assert_eq!(elements(&rules, tag), ["auth_admin"], "{tag}");
    }
    // Nothing that lets a user through without a password or keeps the answer.
    for weaker in ["yes", "auth_self", "auth_admin_keep", "auth_self_keep"] {
        assert!(!rules.contains(&format!(">{weaker}<")), "{weaker}");
    }
}

#[test]
fn the_action_is_for_dpkg_alone_and_shows_no_window_of_its_own() {
    let rules = rules();
    assert_eq!(rules.matches("<action ").count(), 1);
    assert!(rules.contains(r#"<action id="io.spidercleaner.desktop.run-dpkg">"#));
    let dpkg = ToolPaths::standard().dpkg;
    assert_eq!(
        rules.matches("<annotate ").count(),
        1,
        "only the path of the program"
    );
    assert!(rules.contains(&format!(
        r#"<annotate key="org.freedesktop.policykit.exec.path">{}</annotate>"#,
        dpkg.display()
    )));
    assert!(!rules.contains("allow_gui"));
    assert!(!rules.contains("org.freedesktop.policykit.imply"));
}

#[test]
fn the_words_of_the_prompt_are_true_for_every_caller() {
    // polkit uses this action for every `pkexec /usr/bin/dpkg`, so the prompt names the
    // program and does not claim that an application is being uninstalled.
    let rules = rules();
    let message = elements(&rules, "message");
    assert_eq!(message.len(), 1);
    assert!(message[0].contains("dpkg"));
    assert!(!message[0].contains("apt-get"));
    assert!(!message[0].to_lowercase().contains("uninstall"));
    assert!(!message[0].contains('\u{2014}'));
}

#[test]
fn no_comment_holds_two_hyphens_in_a_row() {
    // XML forbids "--" inside a comment. polkitd reads the file with an XML parser and drops
    // the whole file at the first error, without a word: the action would silently not exist.
    let mut rest = POLICY;
    let mut comments = 0;
    while let Some(start) = rest.find("<!--") {
        let body = &rest[start + 4..];
        let end = body.find("-->").expect("every comment is closed");
        let text = &body[..end];
        assert!(
            !text.contains("--") && !text.ends_with('-'),
            "two hyphens in a row in a comment: {text}"
        );
        comments += 1;
        rest = &body[end + 3..];
    }
    assert!(comments >= 1);
    // The document type and the first line are as polkit's own files have them.
    assert!(
        POLICY.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE policyconfig ")
    );
}
