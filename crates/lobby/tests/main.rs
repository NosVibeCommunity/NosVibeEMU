//! The one integration-test binary of `lobby` (`AGENTS.md` §5). The flows over TCP are tested in `testkit`.

mod cases {
    mod inbound;
    mod random;
    mod rules;
    mod sessions;
    mod texts;
}
