//! Constructs the import does not map: listed in the report, never imported.
mod common;
use common::*;
use kpdb_core::import::model::*;

fn names(r: &kpdb_core::import::ReadResult) -> Vec<String> {
    r.model
        .objects
        .iter()
        .map(|o| o.name.name.clone())
        .collect()
}

#[test]
fn inheritance_leaves_the_whole_hierarchy_unmapped() {
    let r = read_one(
        r#"
public class Animal { public int Id { get; set; } public string Name { get; set; } }
public class Dog : Animal { public int Bones { get; set; } }
public class Rock { public int Id { get; set; } }
public class Ctx : DbContext {
    public DbSet<Animal> Animals { get; set; }
    public DbSet<Dog> Dogs { get; set; }
    public DbSet<Rock> Rocks { get; set; }
}
"#,
    );
    assert_eq!(names(&r), ["Rocks"]);
    assert_eq!(codes(&r), ["KP1410", "KP1410"], "{:?}", r.diagnostics);
    assert!(r.diagnostics[0].message.contains("Animal"));
    assert!(r.diagnostics[1].message.contains("Dog"));
}

#[test]
fn fluent_inheritance_configuration_is_unmapped_too() {
    let r = read_one(
        r#"
public class Shape { public int Id { get; set; } }
public class Ctx : DbContext {
    public DbSet<Shape> Shapes { get; set; }
    protected override void OnModelCreating(ModelBuilder b) {
        b.Entity<Shape>().HasDiscriminator<string>("Kind");
    }
}
"#,
    );
    assert!(names(&r).is_empty());
    assert_eq!(codes(&r), ["KP1410"]);
}

#[test]
fn owned_types_are_listed_and_the_owner_imports_without_them() {
    let r = read_one(
        r#"
[Owned]
public class Address { public string Street { get; set; } }
public class Person {
    public int Id { get; set; }
    public string Name { get; set; }
    public Address Home { get; set; }
    public Address Work { get; set; }
    public Phone Mobile { get; set; }
}
public class Phone { public string Number { get; set; } }
public class Ctx : DbContext {
    public DbSet<Person> People { get; set; }
    protected override void OnModelCreating(ModelBuilder b) {
        b.Entity<Person>().OwnsOne(p => p.Mobile);
    }
}
"#,
    );
    assert_eq!(
        codes(&r),
        ["KP1411", "KP1411", "KP1411"],
        "{:?}",
        r.diagnostics
    );
    assert_eq!(
        table(&r, "People").columns.keys().collect::<Vec<_>>(),
        ["Id", "Name"]
    );
}

#[test]
fn table_splitting_unmaps_every_entity_sharing_a_table() {
    let r = read_one(
        r#"
public class Order { public int Id { get; set; } }
public class OrderDetail { public int Id { get; set; } public string Note { get; set; } }
public class Ctx : DbContext {
    public DbSet<Order> Orders { get; set; }
    public DbSet<OrderDetail> Details { get; set; }
    protected override void OnModelCreating(ModelBuilder b) {
        b.Entity<OrderDetail>().ToTable("Orders");
    }
}
"#,
    );
    assert!(names(&r).is_empty(), "{:?}", names(&r));
    assert_eq!(codes(&r), ["KP1412", "KP1412"]);
}

#[test]
fn types_the_model_cannot_express_are_reported_per_property() {
    let r = read_one(
        r#"
public class Thing {
    public int Id { get; set; }
    public List<string> Tags { get; set; }
    public Dictionary<string, string> Extra { get; set; }
    public string Fine { get; set; }
}
public class Ctx : DbContext {
    public DbSet<Thing> Things { get; set; }
}
"#,
    );
    assert_eq!(codes(&r), ["KP1414", "KP1414"]);
    assert_eq!(
        table(&r, "Things").columns.keys().collect::<Vec<_>>(),
        ["Id", "Fine"]
    );
    let _ = ObjectBody::Enum { values: vec![] };
}

#[test]
fn foreign_keys_to_an_unmapped_entity_are_reported() {
    let r = read_one(
        r#"
public class Animal { public int Id { get; set; } }
public class Dog : Animal { }
public class Owner { public int Id { get; set; } public int DogId { get; set; } public Dog Dog { get; set; } }
public class Ctx : DbContext {
    public DbSet<Animal> Animals { get; set; }
    public DbSet<Dog> Dogs { get; set; }
    public DbSet<Owner> Owners { get; set; }
}
"#,
    );
    assert_eq!(names(&r), ["Owners"]);
    assert!(table(&r, "Owners").foreign_keys.is_empty());
    assert_eq!(
        codes(&r),
        ["KP1410", "KP1410", "KP1413"],
        "{:?}",
        r.diagnostics
    );
}

#[test]
fn syntax_errors_are_reported_and_the_rest_still_reads() {
    let r = read_one(
        r#"
public class Good { public int Id { get; set; } }
public class Ctx : DbContext { public DbSet<Good> Goods { get; set; } }
public class Broken { public int Id { get; set }
"#,
    );
    assert!(codes(&r).contains(&"KP1400"), "{:?}", r.diagnostics);
    assert_eq!(names(&r), ["Goods"]);
}

#[test]
fn no_entities_is_a_warning_not_an_error() {
    let r = read_one("public class Nothing { }");
    assert_eq!(codes(&r), ["KP1401"]);
    assert!(r.diagnostics.iter().all(|d| !d.is_error()));
}
