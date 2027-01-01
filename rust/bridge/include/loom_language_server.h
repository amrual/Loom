#ifndef LOOM_LANGUAGE_SERVER_H
#define LOOM_LANGUAGE_SERVER_H

#include "loom_bridge.h"

LoomBridgeAnswer loom_cli_request(uint64_t unused, const uint8_t *_Nonnull input, size_t length);

#endif
