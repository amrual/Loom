#ifndef LOOM_PAGE_H
#define LOOM_PAGE_H

#include "loom_bridge.h"
#include "loom_vectors.h"

LoomBridgeAnswer loom_page_fill(uint64_t arguments, const uint8_t *_Nonnull strings, size_t length);
LoomBridgeAnswer loom_page_compile_plan(uint64_t name_length, const uint8_t *_Nonnull plan, size_t length);
typedef void (*LoomPageAsk)(uint64_t host, uint32_t kind, uint64_t request, size_t length);
LoomBridgeAnswer loom_color_transform(uint64_t reserved, const uint8_t *_Nonnull input, size_t length);
typedef struct { size_t offset; bool failed; LoomBridgeAnswer output; } LoomBinaryRead;
typedef struct { size_t bytes; int64_t nodes, expressions, strings, collection, shapes; size_t depth; } LoomReadLimits;
LoomBinaryRead loom_document_validate(const uint8_t *_Nonnull bytes, size_t length, LoomReadLimits limits, LoomVectorLimits vectors, bool names, const uint8_t *_Nullable edits, size_t edits_length);
/* One word for each node, after the tables of `loom_document_validate`; then one word for each state slot, then the calls of functions:
 * their number (or all bits set) and, for each, the function and how it is called. */
/* Last, two words with one bit for each kind that a node of the document has, and `LOOM_PROPERTY_WORDS` words with
 * one bit for each property that a node sets. Then the features that older engines of add-ons don't have, after
 * their number: for each the first version that has it and its name, each text as its length and four bytes to a word.
 * Then `LOOM_PAGE_` bits, the number of expressions and of actions, the exclusive actions, the opening header with an
 * expression for each key, the expression of a value plan or all bits set, where the tables of texts and shapes end, and
 * where the expressions begin and end.
 * With `names` the answer is only what a host asks about the program: the texts of pictures, screens, ids and roles, the
 * events with their number of arguments, the calls of actions and those of sources, each with its function and a constant
 * text, the fields that expressions read, and for each action the event that it only sends. */
enum {
    LOOM_NODE_HOLDS_TOOLTIP = 1u << 0,
    LOOM_NODE_CHANGES_CONTENT = 1u << 2,
    LOOM_NODE_SWAPS_CONTENT = 1u << 3,
    LOOM_NODE_ANIMATES = 1u << 4,
    LOOM_NODE_MATCHES_GEOMETRY = 1u << 5,
    LOOM_NODE_TIMED = 1u << 6,
    LOOM_NODE_CUBE = 1u << 7,
    LOOM_NODE_TILTS = 1u << 8,
    LOOM_NODE_HOLDS_SCROLLS = 1u << 9,
    LOOM_NODE_ROWS_SIZED = 1u << 10,
    LOOM_NODE_ROW_KEY_IS_LOCAL = 1u << 11,
    LOOM_NODE_LIVE_SCROLL_STYLE = 1u << 12,
    LOOM_NODE_STYLED_TEXT = 1u << 13,
    LOOM_NODE_HIDES_TEXT = 1u << 14,
    LOOM_NODE_HOLDS_MODEL = 1u << 15,
    LOOM_NODE_HIDES_LOOSE_TEXT = 1u << 16,
    LOOM_NODE_HOLDS_FIELDS = 1u << 24,
    LOOM_PROPERTY_WORDS = 16,
    LOOM_PAGE_READS_IMAGE_SIZES = 1u << 0,
    LOOM_PAGE_WAITS = 1u << 1,
};
size_t loom_list_merge(intptr_t *_Nonnull matched, size_t count, intptr_t *_Nonnull removed, size_t old_count);
uint16_t loom_style_kind_flags(uint8_t id);
LoomBridgeAnswer loom_expression_evaluate(const uint8_t *_Nonnull program, size_t program_length, uint32_t expression, bool app, const uint8_t *_Nonnull input, size_t length, LoomPageAsk _Nonnull ask);
enum {
    LOOM_FACT_WATCHES_CHANGES = 1u << 0,
    LOOM_FACT_PAGES = 1u << 1,
    LOOM_FACT_DECLINES_FOCUS = 1u << 2,
    LOOM_FACT_LOADS_MORE = 1u << 3,
    LOOM_FACT_BINDS_GEOMETRY = 1u << 4,
    LOOM_FACT_BLOCKS_PAGING = 1u << 5,
    LOOM_FACT_SWALLOWS_SCROLL = 1u << 6,
    LOOM_FACT_HAS_DRAG_THRESHOLDS = 1u << 7,
    LOOM_FACT_BUSY = 1u << 8,
    LOOM_FACT_ALWAYS_BUSY = 1u << 9,
    LOOM_FACT_HAS_TRANSITIONS = 1u << 10,
    LOOM_FACT_HAS_OPACITY = 1u << 11,
    LOOM_FACT_HAS_ADJUSTABLES = 1u << 12,
    LOOM_FACT_HEARS_HOVER = 1u << 13,
    LOOM_FACT_HEARS_SCRUB = 1u << 14,
    LOOM_FACT_HEARS_PRESS = 1u << 15,
    LOOM_FACT_TAKES_DROPS = 1u << 16,
    LOOM_FACT_HEARS_PINCH = 1u << 17,
    LOOM_FACT_HEARS_SCROLL = 1u << 18,
    LOOM_FACT_HEARS_LOOK = 1u << 19,
    LOOM_FACT_KEEPS_TIMERS = 1u << 20,
};
/* The page, and what its document uses: the bits above. */
typedef struct { LoomBridgeAnswer answer; uint32_t facts; LoomBridgeAnswer refusal; double lazy_margin; } LoomPageOpening;
/* The reasons of the answer to an opening whose settings end with "check" and a rule set: the page is only read. */
enum { LOOM_RULES_KEPT = 16, LOOM_RULE_BROKEN = 17, LOOM_RULE_BUDGET = 18 };
LoomPageOpening loom_page_open_hosted(const uint8_t *_Nonnull document, size_t length, uint32_t trust, const uint8_t *_Nonnull config, size_t config_length, uint64_t host, LoomPageAsk _Nonnull ask);
bool loom_page_answer(uint64_t request, const uint8_t *_Nonnull answer, size_t length);
enum { LOOM_ELEMENT_SCROLL_STYLE = 1u << 29 };
LoomBridgeAnswer loom_page_element_into(uint64_t id, uint32_t instance, uint8_t *_Nonnull buffer, size_t capacity);
LoomBridgeAnswer loom_page_motion(uint64_t id);
LoomBridgeAnswer loom_page_accessibility_action(uint64_t id, uint64_t revision, uint32_t row, uint32_t action, const uint8_t *_Nonnull input, size_t length);
LoomBridgeAnswer loom_page_observe(uint64_t id, const uint8_t *_Nonnull request, size_t length);
LoomBridgeAnswer loom_page_input(uint64_t id, const uint8_t *_Nonnull commands, size_t length);
LoomBridgeAnswer loom_page_advance(uint64_t id, const uint8_t *_Nonnull commands, size_t length);

#endif
