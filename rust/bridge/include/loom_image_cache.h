#ifndef LOOM_IMAGE_CACHE_H
#define LOOM_IMAGE_CACHE_H
#include "loom_bridge.h"

typedef struct {
    intptr_t countLimit, byteLimit, volatileByteLimit;
    double idleTimeout, closedScopeGrace, volatileAfter, sweepInterval;
} LoomImageStoragePolicy;

typedef struct {
    uint64_t index;
    LoomImageStoragePolicy policy;
    bool automatic;
} LoomImageStorage;

typedef struct {
    size_t image;
    intptr_t cost;
    bool sample;
} LoomImageResident;

typedef struct {
    size_t owners;
    uint64_t generation;
    double used;
    bool storable, purged, prepared, rejected, park, release;
    uint8_t region, padding;
} LoomImageProbe;
static const uint8_t LoomIndividualImage = 0, LoomFirstSlice = 1, LoomNextSlice = 2;

typedef struct {
    size_t slot, removed, count, parkedCount, capacity;
    intptr_t resident, parked, freed;
    double delay;
    bool keepTimer, found, orphaned;
} LoomImageChange;

LoomImageChange loom_image_expired(uint64_t cache, double now, bool pressure, bool finishing,
    LoomImageProbe *_Nullable probes, size_t count);
size_t loom_image_due(uint64_t cache, intptr_t key, bool touch, double now);
LoomImageChange loom_image_keeps_timer(LoomImageStorage *_Nonnull storage, intptr_t key, LoomImageResident picture, bool restoring,
    double now, double wall, double scheduled, size_t *_Nullable removed, size_t capacity);
LoomImageChange loom_image_scope_exit(uint64_t cache, intptr_t scope, size_t image, double now,
    size_t *_Nullable removed, size_t capacity);
#endif
