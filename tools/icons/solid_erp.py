# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""ERP tab of the Solid style (see solid.py)."""
from solid import arrow, glyph
from solid_file import _spin, box, free, many


def _plug(g, gap):
    """A plug (left) and its socket (right), `gap` apart."""
    many(g, "ink", [box(2, 9, 12, 23), box(12, 11, 17, 14), box(12, 18, 17, 21)])
    g.poly([(17 + gap, 7), (30, 7), (30, 25), (17 + gap, 25)], "act")


@glyph("erp-connect")
def connect(g):
    _plug(g, 2)


@glyph("erp-disconnect")
def disconnect(g):
    many(g, "ink", [box(2, 5, 10, 19), box(10, 7, 14, 10), box(10, 14, 14, 17)])
    g.poly([(20, 3), (30, 3), (30, 21), (20, 21)], "faded")
    g.badge("cross")


@glyph("program-get")
def program_get(g):
    g.rect(2, 3, 30, 29, "sheet")
    g.rect(2, 3, 30, 9, "ink")
    g.poly(arrow((16, 26), (0, 1), 7, 7, 2.5, 14), "act")


@glyph("erp-send")
def send(g):
    free(g, [(2, 14), (30, 2), (12, 19)], "act")
    free(g, [(30, 2), (21, 30), (12, 19)], "ink")


@glyph("erp-last")
def last(g):
    g.rect(2, 2, 28, 26, "body")
    g.rect(11, 2, 19, 12, "ink", radius=False)
    g.badge("check")


@glyph("erp-revisions")
def revisions(g):
    g.rect(10, 2, 30, 18, "body")
    g.rect(6, 8, 26, 24, "body")
    g.rect(2, 14, 22, 30, "act")


@glyph("erp-progress")
def progress(g):
    g.rect(2, 3, 18, 10, "act")
    g.rect(8, 13, 24, 19, "act")
    g.rect(16, 22, 30, 29, "body")


@glyph("erp-element")
def element(g):
    free(g, [(11, 8), (20, 13), (11, 18), (2, 13)], "faded")
    free(g, [(2, 13), (11, 18), (11, 30), (2, 25)], "ink")
    free(g, [(20, 13), (20, 25), (11, 30), (11, 18)], "joined")
    free(g, _spin(arrow((0, 0), (1, 0), 6, 6, 2.2, 13), (30, 2)), "act")


@glyph("erp-open")
def open_(g):
    g.poly([(2, 8), (16, 8), (16, 16), (24, 16), (24, 30), (2, 30)], "sheet")
    g.poly([(2, 8), (14, 8), (14, 13), (2, 13)], "ink")
    free(g, _spin(arrow((0, 0), (1, 0), 7, 7, 2.6, 18), (30, 2)), "act")
