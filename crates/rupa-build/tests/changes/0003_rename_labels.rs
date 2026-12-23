//! Rename the labels to tags.

rupa::schema_change! {
    pub RenameLabels;

    up {
        #[derive(std::hash::Hash)]
        alter_table "labels" {
            rename label to name;
            drop legacy;
            /// Where it links to.
            #[serde(skip)] add slug: Option<String>;
        }
        rename_table "labels" to "tags";
    }
}
