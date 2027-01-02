#ifndef LOOM_SHOWN_TEXT_H
#define LOOM_SHOWN_TEXT_H
#include "loom_scroll.h"
typedef struct { intptr_t start, end; } LoomShownRange;
LoomShownRange loom_field_unit(const uint8_t *_Nonnull text, size_t length, const size_t *_Nonnull cuts, size_t entries, size_t offset, uint32_t action, bool forward, bool windows);
typedef struct { LoomControlRect rect; double flush; } LoomSelectionLine;
bool loom_selection_lines(const LoomSelectionLine *_Nonnull lines, size_t count, double width, double join, double side, double top, double bottom, LoomControlRect *_Nonnull rects);
#endif
