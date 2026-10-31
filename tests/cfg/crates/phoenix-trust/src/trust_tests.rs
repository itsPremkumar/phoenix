// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\trust.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_unclassified_capability_is_external() {
        let policy = HostTrustPolicy::new();
        assert_eq!(
            policy.effective("never-heard-of-it"),
            EffectiveTrustClass::External
        );
    }

    #[test]
    fn the_trust_chain_orders_the_classes() {
        // The declaration order is the trust order, so the derived comparison is the
        // relationship and cannot drift from the prose.
        assert!(EffectiveTrustClass::System.satisfies(EffectiveTrustClass::FirstParty));
        assert!(EffectiveTrustClass::System.satisfies(EffectiveTrustClass::External));
        assert!(EffectiveTrustClass::FirstParty.satisfies(EffectiveTrustClass::User));
        assert!(!EffectiveTrustClass::External.satisfies(EffectiveTrustClass::User));
        assert!(!EffectiveTrustClass::User.satisfies(EffectiveTrustClass::FirstParty));
        assert!(EffectiveTrustClass::External < EffectiveTrustClass::User);
        assert!(EffectiveTrustClass::User < EffectiveTrustClass::FirstParty);
        assert!(EffectiveTrustClass::FirstParty < EffectiveTrustClass::System);
    }

    #[test]
    fn a_trust_class_serialises_but_is_not_deserialised() {
        // `EffectiveTrustClass` deliberately does not implement `Deserialize`, so there
        // is no wire format that turns a string into a privileged class. The property
        // cannot be asserted here, because a test that needed `Deserialize` would not
        // compile. It is enforced by the `phoenix-arch-tests` gate, which reads this
        // file's source and fails if a `Deserialize` impl ever appears.
        let rendered = serde_json::to_string(&EffectiveTrustClass::System).unwrap();
        assert_eq!(rendered, "\"system\"");
    }

    #[test]
    fn a_policy_change_publishes_a_change_before_the_next_dispatch() {
        let mut policy = HostTrustPolicy::new();
        let bus = InvalidationBus::new();
        policy.assign(
            "shell_exec",
            EffectiveTrustClass::FirstParty,
            PolicySource::BundledEntry,
        );
        assert_eq!(
            policy.effective("shell_exec"),
            EffectiveTrustClass::FirstParty
        );

        let mut staged = StagedPolicy::default();
        staged.stage(
            "shell_exec",
            EffectiveTrustClass::External,
            PolicySource::AdminEntry,
        );
        staged.commit(&mut policy, &bus);

        assert_eq!(
            policy.effective("shell_exec"),
            EffectiveTrustClass::External
        );
        let changes = bus.changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].previous, EffectiveTrustClass::FirstParty);
        assert_eq!(changes[0].current, EffectiveTrustClass::External);
    }

    #[test]
    fn a_change_that_moves_nothing_publishes_nothing() {
        let mut policy = HostTrustPolicy::new();
        let bus = InvalidationBus::new();
        policy.assign(
            "shell_exec",
            EffectiveTrustClass::FirstParty,
            PolicySource::BundledEntry,
        );
        let mut staged = StagedPolicy::default();
        staged.stage(
            "shell_exec",
            EffectiveTrustClass::FirstParty,
            PolicySource::AdminEntry,
        );
        staged.commit(&mut policy, &bus);
        assert!(bus.changes().is_empty());
    }
