#ifndef LOOM_TEXT_CHECKING_H
#define LOOM_TEXT_CHECKING_H

#include "loom_bridge.h"

typedef struct { intptr_t location, length; } LoomCheckingRange;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomCheckingRequestMarks, LoomCheckingRequestPlan, LoomCheckingRequestAdjust
} LoomCheckingRequest;
typedef struct { bool marked, pending, updateTyping; LoomCheckingRange next; size_t count; } LoomCheckingFlags;
typedef struct { intptr_t state; LoomCheckingRange spelling; bool hasSkipped; } LoomCheckingMark;

bool loom_checking_record(uint64_t editor, bool reset, bool track, LoomCheckingRange edited, intptr_t delta, intptr_t length);
LoomCheckingRange loom_checking_rechecks(uint64_t editor, bool pending, bool composing, LoomCheckingRange selection);
LoomCheckingFlags loom_checking_classify(LoomCheckingRequest request, uint64_t editor, LoomCheckingRange scope, uint64_t speller, intptr_t *_Nonnull rows, size_t count, bool typing, intptr_t caret, intptr_t length, LoomCheckingRange selection);
LoomCheckingMark loom_checking_mark(uint64_t editor, intptr_t index);
LoomBridgeAnswer loom_editor_spelling_frames(uint64_t editor, double x, double y);
typedef struct { LoomBridgeAnswer token; size_t start, length; bool pending; } LoomEditorProposal;
LoomEditorProposal loom_editor_completed_word(uint64_t editor, size_t caret, bool typed, uint64_t speller);
LoomBridgeAnswer loom_editor_correction(uint64_t editor, uint64_t token, uint64_t speller, size_t caret, size_t start, size_t length);
intptr_t loom_typing_caret(intptr_t caret, const intptr_t *_Nonnull rows, size_t count, intptr_t length, uint64_t editor, uint64_t token);
LoomBridgeAnswer loom_typing_substitutions(const uint16_t *_Nonnull letters, size_t count, size_t shift, bool quotes, bool dashes,
                                           const uint16_t *_Nonnull marks, size_t marks_count);

#endif
