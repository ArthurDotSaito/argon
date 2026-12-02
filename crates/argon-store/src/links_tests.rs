use super::*;

const GHE: &str = "ghe.acme.io";

fn pr(repo: &str, number: u64) -> PrRef {
    PrRef::new(repo, number)
}

#[test]
fn link_is_visible_from_both_sides() {
    let mut store = Store::open_in_memory().unwrap();
    let a = pr("acme/api", 1);
    let b = pr("acme/web", 2);
    store.link_prs("github.com", &a, &b).unwrap();

    assert_eq!(
        store.pr_links("github.com", &a).unwrap(),
        std::slice::from_ref(&b)
    );
    assert_eq!(store.pr_links("github.com", &b).unwrap(), [a]);
}

#[test]
fn linking_in_reverse_does_not_duplicate() {
    let mut store = Store::open_in_memory().unwrap();
    let a = pr("acme/api", 1);
    let b = pr("acme/web", 2);
    store.link_prs("github.com", &a, &b).unwrap();
    store.link_prs("github.com", &b, &a).unwrap();

    assert_eq!(store.pr_links("github.com", &a).unwrap().len(), 1);
    assert_eq!(store.pr_links("github.com", &b).unwrap().len(), 1);
}

#[test]
fn repo_case_is_ignored() {
    let mut store = Store::open_in_memory().unwrap();
    let b = pr("acme/web", 2);
    store
        .link_prs(
            "github.com",
            &PrRef {
                repo: "Acme/API".to_owned(),
                number: 1,
            },
            &b,
        )
        .unwrap();
    store
        .link_prs("github.com", &b, &pr("acme/api", 1))
        .unwrap();

    let links = store.pr_links("github.com", &pr("ACME/Api", 1)).unwrap();
    assert_eq!(links, [b]);
    let from_b = store.pr_links("github.com", &pr("acme/web", 2)).unwrap();
    assert_eq!(from_b, [pr("acme/api", 1)]);
}

#[test]
fn self_link_is_not_stored() {
    let mut store = Store::open_in_memory().unwrap();
    let a = pr("acme/api", 1);
    store
        .link_prs("github.com", &a, &pr("Acme/API", 1))
        .unwrap();

    assert!(store.pr_links("github.com", &a).unwrap().is_empty());
}

#[test]
fn unlink_removes_the_pair_in_either_order() {
    let mut store = Store::open_in_memory().unwrap();
    let a = pr("acme/api", 1);
    let b = pr("acme/web", 2);
    store.link_prs("github.com", &a, &b).unwrap();
    store.unlink_prs("github.com", &b, &a).unwrap();

    assert!(store.pr_links("github.com", &a).unwrap().is_empty());
    assert!(store.pr_links("github.com", &b).unwrap().is_empty());
}

#[test]
fn hosts_do_not_mix() {
    let mut store = Store::open_in_memory().unwrap();
    let a = pr("acme/api", 1);
    let b = pr("acme/web", 2);
    store.link_prs("github.com", &a, &b).unwrap();

    assert!(store.pr_links(GHE, &a).unwrap().is_empty());
    store.unlink_prs(GHE, &a, &b).unwrap();
    assert_eq!(store.pr_links("github.com", &a).unwrap(), [b]);
}

#[test]
fn links_come_back_in_creation_order() {
    let mut store = Store::open_in_memory().unwrap();
    let a = pr("acme/api", 5);
    let first = pr("acme/web", 9);
    let second = pr("acme/api", 1);
    let third = pr("acme/docs", 3);
    store.link_prs("github.com", &a, &first).unwrap();
    store.link_prs("github.com", &second, &a).unwrap();
    store.link_prs("github.com", &a, &third).unwrap();

    assert_eq!(
        store.pr_links("github.com", &a).unwrap(),
        [first, second, third]
    );
}
