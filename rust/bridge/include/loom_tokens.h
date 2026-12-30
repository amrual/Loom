#ifndef LOOM_TOKENS_H
#define LOOM_TOKENS_H
#include "loom_scroll.h"

typedef struct { intptr_t index; uint8_t tag; bool handled; } LoomTokenAction;
typedef struct { double x, y, height; } LoomTokenPosition;
typedef struct { size_t location, length; } LoomTokenRange;

LoomTokenAction loom_token_step(uint8_t key, bool enabled, size_t start, size_t length, intptr_t selected, size_t count, bool removes);
LoomTokenAction loom_token_after_removing(size_t index, size_t count);
LoomTokenPosition loom_token_advance(double x, double y, double item, double next, bool more, double width);

bool loom_token_forward(intptr_t previous, size_t start);
LoomTokenRange loom_token_character(bool forward, size_t start, size_t length, bool focused, size_t count);
double loom_token_line(double text, double width, double padding);
double loom_token_offset(LoomControlRect character, double padding, double from, double width, double line);
#endif
