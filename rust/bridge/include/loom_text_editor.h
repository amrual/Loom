#ifndef LOOM_TEXT_EDITOR_H
#define LOOM_TEXT_EDITOR_H

#include "loom_bridge.h"
#include "loom_text_checking.h"

LoomBridgeAnswer loom_editor_open(uint64_t id, const uint8_t *_Nonnull input, size_t count);
LoomBridgeAnswer loom_editor_lay(uint64_t id, const uint8_t *_Nonnull input, size_t count);
typedef struct { size_t anchor, head; bool isUpstream, hasGoal; double x, y; } LoomEditorPose;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorPermissionPass, LoomEditorPermissionDeny, LoomEditorPermissionAllow,
    LoomEditorPermissionPaste, LoomEditorPermissionUndo, LoomEditorPermissionRedo, LoomEditorPermissionSpeaking
} LoomEditorPermission;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorCommandHost, LoomEditorCommandConsume, LoomEditorCommandMove, LoomEditorCommandSelectAll,
    LoomEditorCommandCopy, LoomEditorCommandCut, LoomEditorCommandDelete, LoomEditorCommandErase,
    LoomEditorCommandPaste, LoomEditorCommandPasteRich, LoomEditorCommandUndo, LoomEditorCommandRedo,
    LoomEditorCommandNewline, LoomEditorCommandTab, LoomEditorCommandUpper, LoomEditorCommandLower,
    LoomEditorCommandCapitalize, LoomEditorCommandReplaceQuotes, LoomEditorCommandReplaceDashes, LoomEditorCommandReplaceText
} LoomEditorCommand;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorCheckingOther, LoomEditorCheckingCheck, LoomEditorCheckingPanel, LoomEditorCheckingIgnore,
    LoomEditorCheckingLearn, LoomEditorCheckingChange, LoomEditorCheckingSpelling, LoomEditorCheckingGrammar,
    LoomEditorCheckingCorrection, LoomEditorCheckingQuotes, LoomEditorCheckingDashes, LoomEditorCheckingReplacement,
    LoomEditorCheckingSmart, LoomEditorCheckingLinks, LoomEditorCheckingDetectors
} LoomEditorChecking;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorRequestTarget, LoomEditorRequestCommand, LoomEditorRequestBegin, LoomEditorRequestEnd,
    LoomEditorRequestRecord, LoomEditorRequestRemove, LoomEditorRequestClear, LoomEditorRequestUndo,
    LoomEditorRequestRedo, LoomEditorRequestNext
} LoomEditorRequest;
typedef struct { LoomEditorRequest request; bool editable, secure, rich; size_t length; uint64_t owner; } LoomEditorQuery;
typedef struct { uint64_t action, released; size_t level; bool applying, undo, redo; } LoomEditorHistory;
typedef struct {
    LoomEditorPose pose;
    LoomEditorPermission permission;
    LoomEditorCommand command;
    LoomEditorChecking checking;
    LoomEditorHistory history;
    LoomBridgeAnswer retired;
} LoomEditorTarget;
LoomEditorTarget loom_editor_target(uint64_t id, const char *_Nonnull name, size_t length, LoomEditorPose pose,
    bool moving, double height, bool windows, bool mac, intptr_t wordStart, size_t wordLength, LoomEditorQuery query);
typedef struct { size_t index, character, letter, nearest; bool isUpstream; } LoomEditorHit;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorPhasePick, LoomEditorPhaseDown, LoomEditorPhaseDrag, LoomEditorPhaseUp, LoomEditorPhaseCharacter
} LoomEditorPhase;
typedef struct {
    LoomEditorPhase phase;
    size_t clicks;
    bool shift, inside;
    size_t anchor, head;
    LoomEditorHit given;
} LoomEditorTouch;
typedef struct {
    LoomEditorHit hit;
    LoomEditorPose pose;
    LoomCheckingRange selection;
    size_t start, length;
    bool pending, drag;
} LoomEditorPointed;
LoomEditorPointed loom_editor_hit(uint64_t id, double x, double y, LoomEditorTouch touch);
LoomBridgeAnswer loom_editor_frames(uint64_t id, const uint8_t *_Nonnull input, size_t count);

#endif
