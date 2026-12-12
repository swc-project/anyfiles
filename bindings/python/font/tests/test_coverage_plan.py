from pathlib import Path

import anyfiles_font as font

FIXTURE = Path(__file__).resolve().parents[4] / "crates/anyfiles_font/tests/fixtures/web.ttf"


def test_plan_font_coverage():
    source = font.open_font(FIXTURE)
    plan = font.plan_font_coverage(source, text="한😄A?A😄")
    assert plan == font.FontCoveragePlan(
        ((65, 65), (0xD55C, 0xD55C)), "U+0041, U+D55C", (63, 0x1F604), "😄?😄"
    )
    assert font.plan_font_coverage(FIXTURE, text=plan.fallback_text).unicode_range is None
    assert font.plan_font_coverage(source, text="").ranges == ()
