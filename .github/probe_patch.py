# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
# probe, never merged: names and times each phase of a save inside ddc-model
def timed(path, name, before, expr, after):
    s = open(path, encoding='utf-8').read()
    old = before + expr + after
    assert old in s, (path, name)
    new = ('({ let t = std::time::Instant::now(); let r = ' + expr +
           '; eprintln!("\\nPROBE phase ' + name + ' {:.0}", t.elapsed().as_secs_f64() * 1000.0); r })')
    open(path, 'w', encoding='utf-8').write(s.replace(old, before + new + after))

m = 'crates/model/src/'
timed(m + 'file.rs', 'content_hash', 'let h = ', 'crate::compare::content_hash_db(&db)', '?;')
timed(m + 'file.rs', 'hand_hash', 'let (hand, n) = ', 'crate::compare::hand_hash_db(&db)', '?;')
timed(m + 'finite.rs', 'scan_numbers', 'if ', 'first_non_finite(db)', '?.is_some()')
timed(m + 'finite.rs', 'shape', 'let seal = ', 'shape(db, &who)', '?;')
timed(m + 'project.rs', 'quick_check', '', 'file::quick(&out)', '?;')
timed(m + 'project.rs', 'sync', '', 'fs::OpenOptions::new().write(true).open(tmp)?.sync_all()', '?;')
timed(m + 'project.rs', 'replace', 'res = ', 'replace(&tmp, dst, on_step)', ';')
