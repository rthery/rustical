#[cfg(test)]
mod tests {
    use crate::tests::{TestStoreContext, test_store_context};
    use rstest::rstest;
    use rustical_ical::AddressObject;
    use rustical_store::{
        Addressbook, AddressbookReadStore, AddressbookWriteStore, Edit, Error, ObjectEdit,
    };

    #[rstest]
    #[tokio::test]
    async fn test_addressbook_store(
        #[from(test_store_context)]
        #[future]
        context: TestStoreContext,
    ) {
        let addr_store = context.await.addr_store;

        let cal = Addressbook {
            id: "addr".to_string(),
            principal: "fake-user".to_string(),
            displayname: None,
            description: None,
            deleted_at: None,
            synctoken: 0,
            push_topic: "alskdj".to_string(),
        };

        assert!(
            addr_store.insert_addressbook(cal).await.is_err(),
            "This should fail due to the user not existing "
        );

        let addr = Addressbook {
            id: "addr".to_string(),
            principal: "user".to_string(),
            displayname: None,
            description: None,
            deleted_at: None,
            synctoken: 0,
            push_topic: "alskdj".to_string(),
        };

        addr_store.insert_addressbook(addr.clone()).await.unwrap();

        assert_eq!(
            addr_store
                .get_addressbook("user", "addr", false)
                .await
                .unwrap(),
            addr
        );

        addr_store
            .delete_addressbook("user", "addr", true)
            .await
            .unwrap();

        let Err(err) = addr_store.get_addressbook("user", "addr", false).await else {
            panic!()
        };
        assert!(err.is_not_found());

        addr_store
            .get_addressbook("user", "addr", true)
            .await
            .unwrap();

        addr_store
            .restore_addressbook("user", "addr")
            .await
            .unwrap();

        addr_store
            .delete_addressbook("user", "addr", false)
            .await
            .unwrap();

        let Err(err) = addr_store.get_addressbook("user", "addr", true).await else {
            panic!()
        };
        assert!(err.is_not_found());
    }

    #[rstest]
    #[tokio::test]
    async fn several_contacts_are_written_together_or_not_at_all(
        #[from(test_store_context)]
        #[future]
        context: TestStoreContext,
    ) {
        let store = context.await.addr_store;
        let book = Addressbook {
            id: "home".to_string(),
            principal: "user".to_string(),
            displayname: None,
            description: None,
            deleted_at: None,
            synctoken: 0,
            push_topic: "home".to_string(),
        };
        store.insert_addressbook(book).await.unwrap();
        let card = |name: &str| {
            let vcf = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:{name}\r\nEND:VCARD\r\n");
            AddressObject::from_vcf(vcf).unwrap()
        };
        let text = |name: &str| card(name).get_vcf().to_owned();
        let edit = |id: &str, edit: Edit<AddressObject>| ObjectEdit {
            principal: "user".into(),
            collection: "home".into(),
            object_id: id.into(),
            edit,
        };
        let names = async || {
            let mut out: Vec<String> = Vec::new();
            for (id, o) in store.get_objects("user", "home").await.unwrap() {
                let name = o.get_vcf().lines().nth(2).unwrap().to_owned();
                out.push(format!("{id} {name}"));
            }
            out.sort();
            out
        };
        let added = vec![
            edit("a", Edit::Add(card("Ann"))),
            edit("b", Edit::Add(card("Bob"))),
        ];
        store.write_all(added).await.unwrap();

        // A phone changed one of the two that are merged.
        store
            .put_object("user", "home", "b", card("Bobby"), true)
            .await
            .unwrap();
        let merge = |old: &str| {
            vec![
                edit(
                    "a",
                    Edit::Replace {
                        object: card("Both"),
                        old: text("Ann"),
                    },
                ),
                edit("b", Edit::Trash { old: text(old) }),
            ]
        };
        let refused = store.write_all(merge("Bob")).await;
        assert!(matches!(refused, Err(Error::Changed)), "{refused:?}");
        assert_eq!(names().await, ["a FN:Ann", "b FN:Bobby"]);
        store.write_all(merge("Bobby")).await.unwrap();
        assert_eq!(names().await, ["a FN:Both"]);
        let trash = store.get_deleted_objects("user", "home").await.unwrap();
        assert_eq!(trash.len(), 1);
        assert_eq!(trash[0].0, "b");

        for e in [Edit::Add(card("Cyd")), Edit::Restore] {
            let refused = store.write_all(vec![edit("a", e)]).await;
            assert!(matches!(refused, Err(Error::Changed)), "{refused:?}");
        }
        let back = vec![
            edit(
                "a",
                Edit::Replace {
                    object: card("Ann"),
                    old: text("Both"),
                },
            ),
            edit("b", Edit::Restore),
        ];
        store.write_all(back).await.unwrap();
        assert_eq!(names().await, ["a FN:Ann", "b FN:Bobby"]);
        // Phones hear of both.
        let (changed, deleted, _) = store.sync_changes("user", "home", 5).await.unwrap();
        assert_eq!((changed.len(), deleted.len()), (2, 0));
    }
}
