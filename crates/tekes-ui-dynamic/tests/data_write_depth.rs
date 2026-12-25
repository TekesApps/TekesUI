use tekes_ui_dynamic::{
    AbsolutePath, DataOp, DataStore, DynamicValue, ResourceQuota, RuntimeErrorKind,
};

#[test]
fn later_delete_cannot_hide_an_overdepth_write() {
    let quota = ResourceQuota::default();
    let mut store = DataStore::new();
    let boundary = "/item".repeat(quota.max_data_depth);
    let path = AbsolutePath::parse(&"/kept".repeat(quota.max_data_depth)).unwrap();
    store.set_local_input(&path, true.into(), &quota).unwrap();
    let before = store.clone();

    // Exercise both a long pointer and an otherwise legal subtree at a deep target.
    for (target, value) in [
        (format!("{boundary}/extra"), DynamicValue::Bool(true)),
        (
            boundary.clone(),
            DynamicValue::Array(vec![DynamicValue::Null]),
        ),
    ] {
        let ops = [
            DataOp::Set {
                path: "/other".into(),
                value: true.into(),
            },
            DataOp::Set {
                path: target.clone(),
                value: value.clone(),
            },
            DataOp::Delete {
                path: "/item".into(),
            },
        ];
        let err = store.apply_ops(&ops, &quota).unwrap_err();
        assert_eq!(
            err.kind,
            RuntimeErrorKind::RecursionLimitExceeded {
                limit: quota.max_data_depth
            }
        );
        assert_eq!(err.path(), Some(target.as_str()));
        assert_eq!(store, before);

        let target = AbsolutePath::parse(&target).unwrap();
        let local_err = store.set_local_input(&target, value, &quota).unwrap_err();
        assert_eq!(local_err.kind, err.kind);
        assert_eq!(store, before);
    }
}
