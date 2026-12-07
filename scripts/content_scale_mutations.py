#!/usr/bin/env python3
"""Negative controls for the window content scale (README, "Content scale").

Each mutation takes out one conversion, or one step of a scale change; the
named assertion of examples/content_scale_probe must then fail.

  content_scale_mutations.py anchors         # any host: every text to replace is there once
  content_scale_mutations.py uikit OUTDIR    # leased Mac: fixture baseline + each mutation

`uikit` runs scripts/check-native-search.py; CONTENT_SCALE_RUNNER names a
wrapper with the same arguments instead (for example one that names the
disposable Simulator differently). CONTENT_SCALE_ONLY=label,label limits a
run. The runner restores every source file byte for byte.
"""
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
WINDOW = 'src/window/'
# The crate denies the full path where the type is imported.
ONE = 'ContentScale::ONE'
FULL = 'crate::window::content_scale::ContentScale::ONE'

# (label, [(file, before, after)], failing assertion)
UIKIT = [
    # What GPUI is told.
    ('scale-factor', [(WINDOW + 'state.rs', 'self.content_scale.scale_factor(self.scale_factor)',
                       'self.scale_factor')], 'set-to-1.25-is-consistent'),
    ('insets', [(WINDOW + 'state.rs', 'convert::logical_insets(&self.insets, self.content_scale)',
                 f'convert::logical_insets(&self.insets, {ONE})')], 'set-to-1.25-is-consistent'),
    ('window-controls', [(WINDOW + 'state.rs',
                          'convert::logical_edges(&self.window_controls, self.content_scale)',
                          f'convert::logical_edges(&self.window_controls, {ONE})')],
     'set-to-1.25-is-consistent'),
    ('input', [(WINDOW + 'input_target.rs', 'convert::logical_input(input, scale)',
                f'{{ let _ = scale; convert::logical_input(input, {ONE}) }}')],
     'tap-hits-button-at-1.25'),
    # What UIKit is told.
    ('drawable', [(WINDOW + 'layout.rs', 'update_drawable_size(content_size.to_device_pixels(scale_factor))',
                   'update_drawable_size(self.state.borrow().logical_bounds().size'
                   '.to_device_pixels(scale_factor))')], 'drawable-is-the-views-at-1.25'),
    ('ime-rect', [(WINDOW + 'text_input/query.rs', 'to_rect(bounds, scale_factor, content)',
                   f'to_rect(bounds, scale_factor, {ONE})')], 'ime-rect-on-drawn-text-at-1.25'),
    ('accessibility', [(WINDOW + 'text_input/accessibility.rs',
                        'let rect = caret_frame(bounds, scale_factor, content);',
                        f'let _ = content; let rect = caret_frame(bounds, scale_factor, {ONE});')],
     'accessibility-caret-at-1.25'),
    ('text-point', [(WINDOW + 'text_input/query.rs', 'geometry::point(point, content)',
                     f'{{ let _ = content; geometry::point(point, {ONE}) }}')],
     'point-finds-drawn-cell-at-1.25'),
    ('inline-frame', [(WINDOW + 'native_inline_field/present.rs', 'convert::cg_rect(bounds, scale)',
                       f'convert::cg_rect(bounds, {FULL})')], 'inline-field-covers-label-at-1.25'),
    ('inline-font', [(WINDOW + 'native_inline_field/controller.rs', 'font_size: points(style.font_size),',
                      'font_size: style.font_size,')], 'inline-field-covers-label-font-at-1.25'),
    ('edit-menu', [(WINDOW + 'edit_menu.rs', 'convert::cg_point(at, window.state.borrow().content_scale)',
                    f'convert::cg_point(at, {FULL})')], 'edit-menu-at-its-point-at-1.25'),
    ('search-anchor', [(WINDOW + 'native_modal/panel.rs', 'convert::cg_rect(request.anchor, scale)',
                        f'{{ let _ = scale; convert::cg_rect(request.anchor, {ONE}) }}')],
     'search-anchor-on-drawn-element-at-1.25'),
    ('search-margin', [(WINDOW + 'native_modal/panel.rs', 'left: scale.to_points(16.0),', 'left: 16.0,')],
     'search-left-of-first-at-1.25'),
    ('search-header', [(WINDOW + 'native_modal/panel.rs',
                        'table.setSectionHeaderHeight(scale.to_points(28.0));', '')],
     'search-texts-fit-at-1.25'),
    ('search-header-padding', [(WINDOW + 'native_modal/panel.rs',
                                'table.setSectionHeaderTopPadding(scale.to_points(22.0));', '')],
     'search-header-at-1.25'),
    # The change itself.
    ('not-deferred', [(WINDOW + 'scene.rs', 'window.defer(Window::apply_content_scale);',
                       'window.apply_content_scale();')], 'set-to-1.25-waits-for-the-update'),
    ('same-value', [(WINDOW + 'scene.rs', 'if state.requested_content_scale == scale {', 'if false {'),
                    (WINDOW + 'layout.rs', 'state.closed || state.content_scale == state.requested_content_scale',
                     'state.closed')], 'set-to-1-is-one-change'),
    ('not-reported', [(WINDOW + 'layout.rs', 'state.scale_factor != scale_factor || content_rescaled;',
                       'state.scale_factor != scale_factor;')], 'set-to-1.25-in-force'),
    ('caret-not-read-again', [(WINDOW + 'layout.rs', 'self.text_input.content_scale_changed();', '')],
     'set-to-1.25-rereads-the-caret'),
    ('open-field-left-behind', [(WINDOW + 'layout.rs', 'self.content_scale_changed_inline();', '')],
     'open-inline-field-follows-at-2'),
]


def selected(label):
    only = os.environ.get('CONTENT_SCALE_ONLY')
    return not only or label in only.split(',')


def anchors():
    missing = 0
    for label, edits, _ in UIKIT:
        for relative, before, _ in edits:
            count = (ROOT / relative).read_text().count(before)
            if count != 1:
                print(f'ANCHOR {label}: {count} times in {relative}: {before!r}')
                missing += 1
    print(f'ANCHORS {len(UIKIT)} mutations, {missing} not unique')
    sys.exit(1 if missing else 0)


def uikit(out):
    script = os.environ.get('CONTENT_SCALE_RUNNER', str(ROOT / 'scripts' / 'check-native-search.py'))
    common = ['--example', 'content_scale_probe', '--test', 'ContentScale/testContentScale', '--prefix', 'SCALE']
    runs = [('baseline', [], None)] + UIKIT + [('restored', [], None)]
    verdicts = []
    for label, edits, assertion in runs:
        if not selected(label):
            continue
        args = [sys.executable, script, *common, '--output', f'{out}/{label}', '--label', label]
        for edit in edits:
            args += ['--mutate', json.dumps(edit)]
        if assertion:
            args += ['--expect-assert', assertion]
        result = subprocess.run(args, cwd=ROOT)
        verdicts.append((label, assertion, result.returncode == 0))
        print(f'UIKIT_RUN {label} expect={assertion} ok={result.returncode == 0}', flush=True)
    for line in verdicts:
        print('UIKIT_VERDICT', *line)
    sys.exit(0 if all(ok for _, _, ok in verdicts) else 1)


if __name__ == '__main__':
    if sys.argv[1:] == ['anchors']:
        anchors()
    elif sys.argv[1:2] == ['uikit'] and len(sys.argv) == 3:
        uikit(sys.argv[2])
    else:
        sys.exit(__doc__)
