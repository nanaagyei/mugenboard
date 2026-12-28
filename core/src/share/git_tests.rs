use super::*;

#[test]
fn only_addresses_git_can_be_asked_for_safely() {
    for good in [
        "https://github.com/ama/launch.git",
        "ssh://git@example.org:2222/ama/launch",
        "git@github.com:ama/launch.git",
        "board:ama/launch.git",
    ] {
        assert_eq!(checked_address(&format!(" {good}\n")).unwrap(), good);
    }
    for bad in [
        "",
        "-oProxyCommand=touch",
        "ext::sh -c touch",
        "ext::touch",
        "http://github.com/ama/launch",
        "https://ama:secret@github.com/ama/launch",
        "https://token@github.com/ama/launch",
        "ssh://ama:secret@example.org/launch",
        "ssh://-oProxyCommand=touch/launch",
        "-host:launch",
        "file:///srv/launch",
        "//server/share",
        "launch.git",
        "a b:c",
        "git@example.org:",
        "fd::17",
    ] {
        assert!(checked_address(bad).is_err(), "{bad}");
    }
    #[cfg(unix)]
    assert!(checked_address("/srv/launch.git").is_ok());
}

#[test]
fn github_is_known_by_its_addresses() {
    for address in
        ["https://github.com/ama/launch.git", "git@github.com:ama/launch", "ssh://git@github.com/ama/launch/"]
    {
        assert_eq!(on_github(address), Some("ama/launch"));
    }
    for address in ["https://example.org/ama/launch", "https://github.com/ama", "https://github.com/ama/launch/../x"] {
        assert_eq!(on_github(address), None);
    }
}

#[test]
fn only_files_with_expected_names_are_ours() {
    for ours in [
        "mugen.json",
        "members/00000000.json",
        "changes/0123456789abcdef/00001/00001234.json",
        "base/0123456789abcdef.json",
        "requests/0123456789abcdef.json",
        "files/0a/0a23456789abcdef0123456789abcdef",
    ] {
        assert!(is_ours(ours), "{ours}");
    }
    for not in [
        "README.md",
        "members/0.json",
        "members/+0000001.json",
        "changes/0123456789abcdef/00000/00001234.json",
        "changes/0123456789ABCDEF/00001/00001234.json",
        "changes/../00001/00001234.json",
        "base/../../etc.json",
        ".git/hooks/pre-push",
        "files/0b/0a23456789abcdef0123456789abcdef",
        "files/0a/0a23456789ABCDEF0123456789abcdef",
        "files/0a/plan.pdf",
        "files/../0a23456789abcdef0123456789abcdef",
    ] {
        assert!(!is_ours(not), "{not}");
    }
}

#[test]
fn what_git_says_comes_in_plain_words() {
    let folder = std::env::temp_dir().join(format!("mugen-git-words-{}", crate::db::new_id()));
    let route = GitRoute::open(&folder, "https://github.com/ama/launch.git").unwrap();
    for (said, told) in [
        ("fatal: could not read Username for 'https://github.com': terminal prompts disabled", "isn't signed in"),
        (
            "git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.",
            "isn't signed in",
        ),
        ("Host key verification failed.\nfatal: Could not read from remote repository.", "doesn't know"),
        (
            "remote: Permission to ama/launch.git denied to ben.\nfatal: unable to access '…': The requested URL returned error: 403",
            "can't write",
        ),
        ("ERROR: Repository not found.\nfatal: Could not read from remote repository.", "isn't on github.com"),
        ("fatal: unable to access '…': Could not resolve host: github.com", "Can't reach github.com"),
        ("ssh: connect to host github.com port 22: Connection timed out", "Can't reach github.com"),
        ("fatal: something else", "Git said: something else"),
    ] {
        let text = route.explain(&CoreErrorText(said.into())).to_string();
        assert!(text.contains(told), "{said} → {text}");
    }
    route.forget().unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn ssh_asks_nothing_and_another_program_is_left_alone() {
    assert!(quiet_ssh(None).starts_with("ssh -o BatchMode=yes"));
    assert!(quiet_ssh(Some("/usr/bin/ssh -i ~/.ssh/key".into())).contains("key -o BatchMode=yes"));
    assert_eq!(quiet_ssh(Some("plink -batch".into())), "plink -batch");
}
