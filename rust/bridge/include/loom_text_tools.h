#ifndef LOOM_TEXT_TOOLS_H
#define LOOM_TEXT_TOOLS_H

#include "loom_bridge.h"
#include "loom_scroll.h"
#include "loom_text_checking.h"
#include "loom_text_editor.h"

const char *_Nullable loom_editor_command(bool mac, bool windows, uint16_t code, uint8_t letter, uint32_t flags);

typedef struct { intptr_t start, length, base, font, kern, ink, strike, underline; } LoomSpanFields;
size_t loom_span_plan(intptr_t length, const LoomSpanFields *_Nonnull marks, size_t count, LoomSpanFields *_Nonnull output, size_t capacity);

size_t loom_text_link_batch(const uint8_t *_Nullable text, size_t length, uint32_t kinds, const uint32_t *_Nullable system, size_t known, uint32_t *_Nonnull answer, size_t count);

typedef struct { bool copy, move, generic; } LoomDropOffer;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorOpStorage, LoomEditorOpSelect, LoomEditorOpFilter,
    LoomEditorOpMark = 4, LoomEditorOpUnmark = 6,
    LoomEditorOpTyping = 8, LoomEditorOpDeleting, LoomEditorOpOther, LoomEditorOpBreak,
    LoomEditorOpClamp, LoomEditorOpInsert, LoomEditorOpMove
} LoomEditorOp;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorInputNone, LoomEditorInputTyping, LoomEditorInputStart, LoomEditorInputUpdate,
    LoomEditorInputRestore, LoomEditorInputClear, LoomEditorInputCommit
} LoomEditorInput;
typedef struct { size_t end; bool typing, deleting; } LoomEditRun;
typedef struct {
    LoomEditorPose pose;
    intptr_t caret;
    uint64_t tracking;
    LoomCheckingRange marked, saved, dragged, replacement;
    LoomCheckingRange selection, changed;
    LoomEditRun run;
    bool disjoint, begin, finish, discard;
    LoomEditorInput input;
} LoomEditorPositions;
LoomEditorPositions loom_editor_follow(LoomEditorPositions positions, LoomEditorOp operation, LoomCheckingRange range,
    LoomCheckingRange clause, intptr_t count, intptr_t length, intptr_t original, bool external);

typedef struct { double lower, upper; } LoomClusterWidths;
typedef struct { intptr_t end, level, paragraph; } LoomBidiPart;
typedef struct {
    double size, weight;
    size_t family, features;
    uint32_t flags;
    bool isMonospaced;
} LoomLabelFace;
typedef struct { intptr_t end, style; } LoomLabelSpan;
typedef struct {
    double ascent, descent, leading, kern, width;
    intptr_t font;
    bool attached, token;
} LoomLabelLook;
LoomBridgeAnswer loom_label_open(const char *_Nullable text, size_t length, const uint8_t *_Nullable names, size_t size,
                                 const LoomLabelFace *_Nullable faces, size_t count, const LoomLabelSpan *_Nullable spans, size_t spanCount,
                                 const LoomLabelLook *_Nullable looks, size_t lookCount);
LoomBridgeAnswer loom_text_question(uint64_t options, const uint8_t *_Nonnull data, size_t count);

typedef struct {
    intptr_t location, length, style, logical;
    double x, advance;
    bool isRightToLeft, isToken, hasColor;
} LoomPlacedGlyph;
typedef struct { intptr_t location, length; double min, max; bool isRightToLeft, isToken; } LoomLabelRun;
typedef struct {
    intptr_t location, length;
    double width, trailing, ascent, descent, leading, x, y;
    intptr_t cutStart, cutEnd, logical;
    size_t glyphs, runs;
    bool containsRTL, startsRTL, isCut;
    bool boxed, isMark;
} LoomLabelRow;

typedef struct { intptr_t limit; uint8_t mode; } LoomLabelStack;
typedef struct {
    intptr_t endsAt;
    uint32_t end;
    bool composes;
    double advance, first, ltr, rtl;
    intptr_t containsAt;
    bool skipLeading;
} LoomLabelStacking;

typedef struct {
    intptr_t start, length;
    double width, height, spacing, lift, indent, reserve;
    intptr_t above;
    LoomLabelStack stack;
    uint8_t alignment, truncation;
    bool cutsOnlyWhenTextRemains, keepsWidestLine, breaksClusters;
    bool natural, indentsFromRight, fixed;
    double fixedBaseline;
} LoomLabelAsk;
typedef struct { uint64_t id; intptr_t start, length; } LoomLabelMark;
typedef struct {
    intptr_t start, length, id;
    double padding, trailing, header, headerWidth;
    bool measured;
} LoomLayoutBlock;
typedef struct {
    intptr_t length, limit;
    double width, lineHeight, spacing, lift, offset, cutWidth, cutHeight;
    bool leadingCut, hasCut, quote, clips, textView;
} LoomBlockOptions;
typedef struct {
    intptr_t index, start, length;
    double y, width, height;
} LoomBlockBackdrop;
#ifdef __APPLE__
#include <TargetConditionals.h>
#if TARGET_OS_OSX
#include <CoreFoundation/CoreFoundation.h>
typedef struct { LoomLabelAsk label; intptr_t first; bool exact, hardBreaks, prose; } LoomStackedAsk;
typedef struct {
    double width, height, boxWidth;
    size_t boxes;
    intptr_t markAt;
    bool wantsMark, markStyled, truncated, hasSource, isShort;
    LoomLabelStacking stacking;
} LoomStacked;
typedef struct { intptr_t location, length; double x, y, width; bool boxed, containsRTL; } LoomStackedRow;
typedef struct { intptr_t start, length; } LoomLineSpan;
CFArrayRef _Nullable loom_label_stacked(CFAttributedStringRef _Nonnull text, CFTypeRef _Nonnull typesetter, CFStringRef _Nonnull filler, CFTypeRef _Nullable mark,
                                        CFArrayRef _Nullable known, const LoomLineSpan *_Nullable spans, size_t count, LoomStackedAsk ask,
                                        const LoomBlockOptions *_Nullable options, size_t described, const LoomLayoutBlock *_Nullable blocks, size_t total,
                                        LoomStackedRow *_Nullable rows, size_t rowRoom, LoomBlockBackdrop *_Nullable boxes, size_t boxRoom,
                                        LoomStacked *_Nonnull found) CF_RETURNS_RETAINED;
#endif
#endif
typedef struct {
    double width, height, boxWidth;
    size_t lines, glyphs, runs, boxes;
    intptr_t markAt;
    bool laid, truncated, wantsMark, markStyled, isShort, hasSource;
    LoomClusterWidths keeps;
} LoomLabelLay;
LoomLabelLay loom_label_lay(uint64_t label, const char *_Nullable text, size_t length, LoomLabelAsk ask, LoomLabelMark mark, const LoomBlockOptions *_Nullable options, size_t described,
                            const LoomLayoutBlock *_Nullable blocks, size_t total,
                            LoomLabelRow *_Nullable rows, size_t rowRoom, LoomPlacedGlyph *_Nullable placed, size_t places,
                            LoomLabelRun *_Nullable runs, size_t runRoom, LoomBlockBackdrop *_Nullable boxes, size_t boxRoom);

#define LOOM_TEXT_SAVE 1u
#define LOOM_TEXT_CONFIGURE 2u
#define LOOM_TEXT_SELECT 3u
#define LOOM_TEXT_QUOTES 4u
#define LOOM_TEXT_BACKGROUNDS 5u
#define LOOM_TEXT_HOST 6u
#define LOOM_TEXT_INSIDE 7u
#define LOOM_TEXT_OUTSIDE 8u
#define LOOM_TEXT_LINES 9u
#define LOOM_TEXT_STRIKES 10u
#define LOOM_TEXT_UNDERLINES 11u
#define LOOM_TEXT_RESTORE 12u
#define LOOM_TEXT_IMAGES 13u
#define LOOM_TEXT_STEP_LIMIT 12

typedef struct {
    bool hosted, isolated, selection, quotes, backgrounds, spoilers, shown, only, piece, strikes, underlined, images;
} LoomTextPaint;

#define LOOM_TEXT_SKIP 0u
#define LOOM_TEXT_LINE 1u
#define LOOM_TEXT_RUNS 2u
#define LOOM_TEXT_COLOR 3u
#define LOOM_TEXT_SPLIT 4u
#define LOOM_TEXT_RECOLOR 5u
typedef struct { size_t start, length; } LoomPaintRange;
typedef struct {
    LoomPaintRange span;
    double top, bottom, min_y, max_y;
    bool drifts, truncated, recolor, native_inks;
} LoomPaintLine;
typedef struct { uint32_t mode; intptr_t index; bool save; } LoomLinePaint;
size_t loom_text_steps(LoomTextPaint paint, uint32_t *_Nonnull steps, size_t capacity, const LoomPaintLine *_Nonnull lines, size_t count, const LoomPaintRange *_Nonnull colors, size_t inks, LoomLinePaint *_Nonnull ops);
typedef struct { double x, y, width, height; } LoomPaintBounds;
#define LOOM_TEXT_COMPACT 1
#define LOOM_TEXT_ORIGIN 2
#define LOOM_TEXT_LIVE 3
#define LOOM_TEXT_FULL 4
#define LOOM_TEXT_CROP 5
#define LOOM_TEXT_CANVAS 6
#define LOOM_TEXT_STREAM 7
#define LOOM_TEXT_TALL 8
typedef struct {
    LoomPaintBounds frame, ink;
    double width, height, scale, image_scale, leading, top, trailing, bottom, outset_x, outset_y;
    uint8_t kind, align, mode;
    bool hosted, smooth, fractional, wrapped, measured, piece, direct, shown, only, spoiler;
} LoomTextPlacement;
typedef struct {
    LoomPaintBounds frame;
    double x, y;
    size_t crop_x, crop_y;
    uint8_t mode;
    bool needs_ink, reuses;
} LoomTextImage;
LoomTextImage loom_text_image_place(LoomTextPlacement request);

typedef struct { int64_t index; double x, advance; } LoomPieceGlyph;
typedef struct { size_t start, end; double left, right; } LoomPieceSpan;
size_t loom_text_piece_spans(const LoomPieceGlyph *_Nonnull glyphs, size_t count, int64_t start, int64_t end, bool slabs, bool token, double edge, LoomPieceSpan *_Nonnull spans);
typedef struct { double x, y, width, height; } LoomPieceClip;
LoomPieceClip loom_text_piece_clip(double left, double right, double edge, double origin, double scale, double offset, double inverse, bool underline, double y, double height);

typedef struct { size_t old_start, old_end, new_start, new_end; } LoomTextWindow;

typedef struct { size_t start, end; double x, baseline, ascent, descent; bool mixed; } LoomTextMorphLine;
typedef struct { size_t width, height; double scale, outset_x, outset_y; } LoomTextMorphRaster;
typedef struct { size_t old_units, new_units, old_lines, new_lines; bool keeps_lines; } LoomTextMorphSize;
typedef struct {
    double x, y, width, height, to_x, to_y, to_width, to_height;
    bool changed, same_target, slides, plain, empty, uncovered, reduced, attached, morphs, stream;
    double caret, shown;
    bool suffix;
} LoomTextMorphRequest;
typedef struct {
    LoomTextWindow redrawn, lines;
    double x, y;
    bool whole, windowed, needs_old, keep, build, fallback, cancel, stream;
    double start, end, edge, delay, duration, leave, show, x1, y1, x2, y2;
    size_t atlas_width, atlas_height;
} LoomTextMorphEdit;
typedef struct { size_t unit, line; double x, y, width, height; int64_t style; } LoomTextMorphLetter;
typedef struct { double x, y, scale, opacity; } LoomTextMorphPose;
// One layer of a morph. group: 0 leaving, 1 moving, 2 entering. picture: 0 old letters, 1 new letters, 2 old text,
// 3 new text, 4 a fill behind, 5 a fill in front; fill is the number of that fill. eases is false when the animation of the view moves it.
typedef struct {
    uint32_t group, picture;
    size_t fill;
    double x, y, width, height;
    double part_x, part_y, part_width, part_height;
    LoomTextMorphPose from, to;
    bool eases;
    double travel, travel_delay, fade, fade_delay;
} LoomTextMorphLayer;
typedef struct { LoomControlRect frame, clip; double shift_x, shift_y; LoomControlRect contents; } LoomTextMorphCell;
typedef struct { bool next, behind; double x, y, width, height; } LoomTextMorphFill;
typedef struct {
    size_t old_units, new_units, old_letters, new_letters;
    LoomTextWindow window;
    uint32_t mode;
    double x, y, duration, delay;
    bool recolors, curved, springs;
} LoomTextMorphChange;
typedef struct { size_t count; double total, blur_out, blur_in; size_t moved, removed, inserted, lines; } LoomTextMorphPlan;

LoomTextMorphEdit loom_text_morph_edit(const uint16_t *_Nullable units, size_t count, const LoomTextMorphLine *_Nullable lines, size_t line_count, LoomTextMorphSize size, LoomTextMorphRequest request,
                                     LoomTextMorphCell *_Nullable atlas, size_t cells, size_t side, double scale, bool smooth);
LoomTextMorphPlan loom_text_morph_tracks(const uint16_t *_Nonnull units, size_t count, const LoomTextMorphLine *_Nonnull lines, size_t line_count, const double *_Nonnull carets, size_t caret_count,
                                         LoomTextMorphSize size, LoomTextMorphRaster old, LoomTextMorphRaster next,
                                         const LoomTextMorphLetter *_Nonnull old_letters, size_t old_letter_count, const LoomTextMorphCell *_Nonnull old_cells, size_t old_cell_count,
                                         const LoomTextMorphLetter *_Nonnull new_letters, size_t new_letter_count, const LoomTextMorphCell *_Nonnull new_cells, size_t new_cell_count,
                                         const LoomTextMorphFill *_Nonnull fills, size_t fill_count, bool old_hosted,
                                         LoomTextMorphChange change, LoomTextMorphLayer *_Nonnull output, size_t capacity);

LoomBridgeAnswer loom_field_text_runs(const uint8_t *_Nullable text, size_t length, const int64_t *_Nullable starts, size_t count, const int64_t *_Nullable backwards, size_t backwards_count);

#endif
