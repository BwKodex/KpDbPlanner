fn main() {
    let src = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let mut p = tree_sitter::Parser::new();
    p.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).unwrap();
    let t = p.parse(&src, None).unwrap();
    fn go(n: tree_sitter::Node, src: &str, d: usize, f: Option<&str>) {
        let named = n.is_named();
        if named {
            let txt: String = if n.child_count() == 0 { format!(" {:?}", &src[n.byte_range()]) } else { String::new() };
            println!("{}{}{}{}", "  ".repeat(d), f.map(|f| format!("{f}: ")).unwrap_or_default(), n.kind(), txt);
        }
        let mut c = n.walk();
        if c.goto_first_child() {
            loop {
                go(c.node(), src, d + named as usize, c.field_name());
                if !c.goto_next_sibling() { break; }
            }
        }
    }
    go(t.root_node(), &src, 0, None);
}
