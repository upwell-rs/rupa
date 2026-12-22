use rupa_build::Migrations;

fn main() -> Result<(), rupa_build::Error> {
    Migrations::new("primary").compile()?;
    Migrations::new("portable").dir("portable").compile()
}
