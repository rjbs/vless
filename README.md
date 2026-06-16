# vless

A terminal pager for **vCard** and **iCalendar**, in the spirit of
[`jless`](https://github.com/PaulJuliusMartinez/jless). It parses `.vcf` and
`.ics` data into a collapsible, color-coded tree you can navigate with
vim-style keys, search with regular expressions, and skim with light
value enrichment.

vCard (RFC 6350) and iCalendar (RFC 5545) share one underlying content-line
grammar, so a single tool handles both; the format is auto-detected.

## Usage

```sh
vless contacts.vcf
vless calendar.ics
cat *.ics | vless          # reads stdin
vless -r calendar.ics      # start in raw (verbatim) mode
```

When standard output is not a terminal, `vless` prints a plain indented dump
and exits — handy in pipelines (`vless x.ics | grep …`).

## Keys

| Keys | Action |
| --- | --- |
| `j` `k` / `↓` `↑` | move down / up |
| `J` `K` | next / previous sibling |
| `h` `l` / `←` `→` | collapse-or-parent / expand-or-child |
| `H` | jump to parent |
| `space` | toggle fold |
| `c` `C` | collapse (deep with `C`) |
| `e` `E` | expand (deep with `E`) |
| `g g` / `G` | jump to top / bottom |
| `ctrl-d` `ctrl-u` | half page down / up |
| `ctrl-f` `ctrl-b` | full page down / up |
| `z t` `z z` `z b` | scroll focus to top / center / bottom |
| `/` `?` | search forward / backward |
| `n` `N` | next / previous match |
| `*` `#` | search the focused name |
| `m` | toggle raw (verbatim) view |
| `F1` | help |
| `q` | quit |

## Display

- **Components** (`VEVENT`, `VCARD`, `VALARM`, …) are collapsible headers; a
  collapsed one shows its child count.
- **Properties** color by category — when, who, how to reach, and what — to aid
  skimming.
- **Parameters** (`TYPE=work`, `TZID=…`) fold inline on a collapsed property and
  expand into child rows.
- **Light enrichment** of values: date-times (`2026-06-16 12:00:00 UTC`),
  durations (`15 minutes before`), `RRULE` (`weekly on Tue, 6 times`), and
  binary blobs (`<binary, N bytes>`). Press `m` for the verbatim content line.

## Building

```sh
cargo build --release
cargo test
```
