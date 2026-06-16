mod model;
mod parse;

fn main() {
    // Real CLI and TUI arrive in later milestones; for now exercise the pipeline.
    let doc = parse::parse("BEGIN:VCARD\nFN:Ada Lovelace\nEND:VCARD\n");
    let flat = model::flatten(&doc);
    println!("{} rows", flat.len());
}
