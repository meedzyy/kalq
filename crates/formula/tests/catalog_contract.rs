mod common;
#[test]
fn every_catalog_example_executes() {
    let docs = kalq_formula::function_catalog();
    assert_eq!(docs.len(), kalq_formula::supported_functions().len());
    let db = common::db();
    struct Model(common::TestCatalog);
    impl kalq_formula::Catalog for Model {
        fn resolve_table(&self, f: Option<&str>, t: &str) -> Option<kalq_formula::TableInfo> {
            self.0.resolve_table(f, t)
        }
        fn relationship_path(
            &self,
            from: &str,
            to: &str,
        ) -> Option<Vec<kalq_formula::RelationshipJoin>> {
            (from == "\"Table1\"" && to == "\"Orders\"").then(|| {
                vec![kalq_formula::RelationshipJoin {
                    table: to.into(),
                    from_column: "id".into(),
                    to_column: "id".into(),
                }]
            })
        }
    }
    let model = Model(common::catalog());
    for doc in docs {
        assert!(!doc.description.is_empty(), "{}", doc.name);
        assert!(!doc.examples.is_empty(), "{}", doc.name);
        for example in doc.examples {
            let c = kalq_formula::compile(
                &example.formula,
                kalq_formula::Syntax::Excel,
                &model,
                &kalq_formula::CompileOptions {
                    current_table: Some("Table1"),
                    output_name: None,
                },
            )
            .unwrap_or_else(|e| panic!("{}: {e}", example.formula));
            let mut statement = db
                .prepare(&c.query_sql)
                .unwrap_or_else(|e| panic!("{}: {e}\n{}", example.formula, c.query_sql));
            let mut rows = statement.query([]).unwrap();
            while rows.next().unwrap().is_some() {}
        }
    }
}
