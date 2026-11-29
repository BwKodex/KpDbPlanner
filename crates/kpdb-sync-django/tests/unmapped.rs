//! Everything the static reader cannot map is reported, with file and line.
mod common;
use common::*;

fn messages(r: &kpdb_sync_django::DjangoRead) -> Vec<(String, u32, String)> {
    r.diagnostics
        .iter()
        .map(|d| (d.code.to_string(), d.line.unwrap_or(0), d.message.clone()))
        .collect()
}

const SRC: &str = r#"from django.db import models


class Base(models.Model):
    created = models.DateTimeField()

    class Meta:
        abstract = True


class Child(Base):
    name = models.CharField(max_length=5)


class Tag(models.Model):
    label = models.CharField(max_length=5)
    when = models.DurationField()
    ratio = models.CustomThing(precision=3)
    stamp = models.DateTimeField(default=timezone.now)
    peers = models.ManyToManyField("Tag")

    class Meta:
        ordering = ["label"]
        proxy_thing = 1


class Legacy(models.Model):
    class Meta:
        managed = False
"#;

#[test]
fn unmapped_constructs_are_listed_with_lines_and_codes() {
    let r = read_one("blog/models.py", SRC);
    let m = messages(&r);
    let has = |line: u32, needle: &str| {
        m.iter()
            .any(|(c, l, msg)| c == "KP1351" && *l == line && msg.contains(needle))
    };
    assert!(has(4, "Base") && has(4, "abstract"), "{m:?}");
    assert!(has(11, "Child") && has(11, "Base"), "{m:?}");
    assert!(has(17, "DurationField"), "{m:?}");
    assert!(has(18, "CustomThing"), "{m:?}");
    assert!(has(19, "default"), "{m:?}");
    assert!(has(20, "ManyToManyField"), "{m:?}");
    assert!(has(24, "proxy_thing"), "{m:?}");
    assert!(has(27, "Legacy") && has(27, "unmanaged"), "{m:?}");
    // ordering is known and harmless: not reported
    assert!(!m.iter().any(|(_, _, msg)| msg.contains("ordering")));
}

#[test]
fn only_what_can_be_mapped_is_imported() {
    let r = read_one("blog/models.py", SRC);
    let names: Vec<&str> = r
        .model
        .objects
        .iter()
        .map(|o| o.name.name.as_str())
        .collect();
    assert_eq!(names, ["blog_tag"]);
    let t = table(&r, "blog_tag");
    let cols: Vec<&str> = t.columns.keys().map(String::as_str).collect();
    // unmappable fields are left out; a non-literal default is just not carried
    assert_eq!(cols, ["id", "label", "stamp"]);
    assert_eq!(t.columns["stamp"].default, None);
}

#[test]
fn a_syntax_error_is_reported_and_the_rest_still_imports() {
    let r = read_one(
        "blog/models.py",
        "class A(models.Model):\n    x = models.IntegerField()\n\nclass B(models.Model)\n    y = models.IntegerField(\n",
    );
    assert!(
        r.diagnostics.iter().any(|d| d.code == "KP1350"),
        "{:?}",
        r.diagnostics
    );
    assert!(r.model.objects.iter().any(|o| o.name.name == "blog_a"));
}
