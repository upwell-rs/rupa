use rupa_core::ScalarColumn;
use rupa_core::schema::ColumnType;

fn main() {
    let _: ColumnType = <rupa_core::Decimal<4, 6> as ScalarColumn>::COLUMN_TYPE;
}
