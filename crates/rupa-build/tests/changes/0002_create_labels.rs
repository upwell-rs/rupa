//! Create the labels of notes.

use rupa::VarChar;

rupa::schema_change! {
    pub CreateLabels;

    up {
        /// How a label is shown.
        #[derive(serde::Serialize)]
        #[serde(rename_all = "lowercase")]
        create_type "label_kind" enum LabelKind {
            /// As it is.
            #[serde(rename = "flat")] Plain,
            Loud,
        }
        /// Labels attached to notes.
        #[doc(alias = "Sticker")]
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        #[entity(get, insert)]
        #[comment = "One row per label"]
        create_table "labels" {
            #[id(generated)] id: i64,
            /// What it says.
            #[serde(rename = "text")]
            #[comment = "Shown in lists"]
            label: VarChar<64>,
            #[doc(hidden)]
            kind: LabelKind,
            #[serde(rename = "gone")] legacy: Option<i32>,
        }
    }

    down {
        drop_table "labels";
        drop_type enum "label_kind";
    }
}
