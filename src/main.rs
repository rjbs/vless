mod parse;

fn main() {
    // Real CLI and TUI arrive in later milestones; for now exercise the parser.
    let doc = parse::parse("BEGIN:VCARD\nFN:Ada Lovelace\nEND:VCARD\n");
    println!("{doc:?}");
}
