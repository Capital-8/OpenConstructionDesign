# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
import os, pathlib, sys, tempfile, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import i18n_work  # noqa: E402


class Registry(unittest.TestCase):
    def test_rows_of_the_rust_registry(self):
        src = '    En "en" false,\n    PtBr "pt-BR" false,\n    Ar "ar" true,\n'
        self.assertEqual(i18n_work.locale_codes(src), ["en", "pt-BR", "ar"])

    def test_real_registry_has_45_locales(self):
        codes = i18n_work.locales()
        self.assertEqual(len(codes), 45)
        self.assertEqual(codes[:2], ["en", "ru"])


class Damage(unittest.TestCase):
    def test_a_damaged_word_is_found_and_a_genuine_one_is_not(self):
        damaged = "Ret\u00c3\u00a2ngulo"
        genuine = "N\u00c3O, Ret\u00e2ngulo, Fu\u00df\u201c, \u00d8200"
        self.assertEqual(i18n_work.damaged(genuine + "\n" + damaged), [2])

    def test_a_file_holding_another_language_is_found(self):
        en = {str(i): "en%d" % i for i in range(6)}
        pt = {str(i): "pt%d" % i for i in range(6)}
        es = {str(i): "es%d" % i for i in range(6)}
        self.assertEqual(i18n_work.swapped({"en": en, "es": pt, "pt": pt, "pt-BR": pt}, en), [("es", "pt"), ("es", "pt-BR")])
        self.assertEqual(i18n_work.swapped({"en": en, "es": es, "pt": pt}, en), [])


class Gaps(unittest.TestCase):
    def test_doubled_keys_are_reported_within_and_across_files(self):
        with tempfile.TemporaryDirectory() as d:
            a, b = pathlib.Path(d, "a.json"), pathlib.Path(d, "b.json")
            a.write_text('{"x": "1", "x": "1", "y": {"one": "o", "other": "p"}}', encoding="utf-8")
            b.write_text('{"y": "2"}', encoding="utf-8")
            self.assertEqual(i18n_work.doubled([a, b]), [("x", "a.json", "a.json"), ("y", "a.json", "b.json")])

    def test_only_listed_keys_may_be_missing_from_a_full_locale(self):
        en, _ = i18n_work.load_en()
        allowed = i18n_work.untranslated()
        for loc in i18n_work.locales():
            if loc != "en" and not i18n_work.is_variant(loc):
                self.assertEqual([k for k in i18n_work.diff(loc, en)[0] if k not in allowed], [], loc)


class Hashes(unittest.TestCase):
    def test_cmd_noeffect_keys_are_hashed_in_every_locale(self):
        # a translated key without a hash counts as never applied and is re-translated
        en = i18n_work.read(i18n_work.DATA / "en" / "cmd_noeffect.json")
        for loc in i18n_work.locales():
            if loc == "en":
                continue
            have = i18n_work.read(i18n_work.target(loc, "cmd_noeffect"))
            hs = i18n_work.load_hashes(loc)
            for k in have:
                self.assertEqual(hs.get(k), i18n_work.h(en[k]), f"{loc}: {k}")


if __name__ == "__main__":
    unittest.main()
