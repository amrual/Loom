#ifndef LOOM_CODE_EDITOR_H
#define LOOM_CODE_EDITOR_H

#include "loom_bridge.h"

typedef struct { size_t location, length; } LoomCodeSpan;
typedef struct { LoomBridgeAnswer text; LoomCodeSpan range, selection; bool replaces, ranged, selects; } LoomCodeEdit;
typedef struct { double x, y, width, height; } LoomCodeFrame;
typedef struct { size_t index, at, depth; uint8_t step; } LoomCodeBrackets;

typedef struct { int64_t width, height, columns, cellWidth, cellHeight; } LoomCodeSheet;
typedef struct { int64_t width, height; LoomCodeFrame label, picture, topDownLabel, topDownPicture; } LoomCodeCell;

LoomCodeSheet loom_code_sheet(LoomCodeCell *_Nonnull initializedCells, size_t count);
bool loom_code_sheet_fits(double width, double height, double scale, int64_t used);

uint32_t loom_code_colors(uint64_t limit, const uint8_t *_Nonnull input, size_t length, uint8_t *_Nonnull output, size_t count);
uint32_t loom_code_images(uint64_t limit, const uint8_t *_Nonnull input, size_t length, uint8_t *_Nonnull output, size_t count);

LoomBridgeAnswer loom_code_literal(uint64_t limit, const uint8_t *_Nonnull input, size_t length);
LoomBridgeAnswer loom_code_chrome(bool dark);
LoomBridgeAnswer loom_code_format_hex(double red, double green, double blue, double alpha);

typedef struct { size_t count, length; bool nonASCII; } LoomCodeLineInfo;
LoomCodeLineInfo loom_code_lines(const uint8_t *_Nonnull text, size_t length, size_t *_Nonnull starts, size_t count);
LoomCodeLineInfo loom_code_lines_edit(size_t *_Nonnull starts, size_t count, size_t oldLength, LoomCodeSpan range, const uint8_t *_Nonnull text, size_t length, size_t newLength);
size_t loom_code_lines_locate(const size_t *_Nonnull starts, size_t count, size_t length, size_t offset);

LoomCodeEdit loom_code_typing(uint8_t syntax, uint8_t action, const uint16_t *_Nonnull text, size_t count, intptr_t location, intptr_t length,
                              const uint8_t *_Nonnull typed, size_t size);
LoomCodeBrackets loom_code_typing_brackets(const uint16_t *_Nonnull text, size_t count, intptr_t caret, LoomCodeBrackets search, bool ignored);
intptr_t loom_code_snippet_caret(const uint8_t *_Nonnull snippet, size_t length);

#endif
