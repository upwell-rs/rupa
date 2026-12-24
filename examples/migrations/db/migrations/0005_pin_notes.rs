//! Let a note be pinned to the top of the list.

rupa::schema_change! {
    /// Adds `notes.pinned`.
    pub PinNotes;

    up {
        alter_table "notes" {
            /// Whether the note stays at the top of the list.
            #[column(default = "0")]
            add pinned: bool;
        }
    }

    down {
        alter_table "notes" {
            drop pinned;
        }
    }
}
