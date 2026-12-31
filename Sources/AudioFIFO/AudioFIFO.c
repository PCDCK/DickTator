#include "AudioFIFO.h"
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

enum { capacity = 32, limit = 8192 };
struct AudioFIFO {
    atomic_uint write, read;
    atomic_bool failed, cancelled, enabled;
    unsigned channels, length[capacity];
    uint64_t host_time[capacity];
    float samples[];
};

AudioFIFO *fifo_create(unsigned channels) {
    if (!channels || channels > 16) return NULL;
    AudioFIFO *q = calloc(1, sizeof(AudioFIFO) + channels * limit * capacity * sizeof(float));
    if (q) {
        q->channels = channels;
        atomic_init(&q->write, 0);
        atomic_init(&q->read, 0);
        atomic_init(&q->failed, false);
        atomic_init(&q->cancelled, false);
        atomic_init(&q->enabled, true);
    }
    return q;
}
void fifo_destroy(AudioFIFO *q) { free(q); }
void fifo_enable(AudioFIFO *q, bool enabled) { atomic_store(&q->enabled, enabled); }
bool fifo_failed(AudioFIFO *q) { return atomic_load(&q->failed); }
void fifo_cancel(AudioFIFO *q) { atomic_store(&q->cancelled, true); }
bool fifo_cancelled(AudioFIFO *q) { return atomic_load(&q->cancelled); }
unsigned fifo_count(AudioFIFO *q) { return atomic_load(&q->write); }

void fifo_push_tap(AudioFIFO *q, const AudioBufferList *source, uint64_t host_time) {
    if (!atomic_load(&q->enabled) || !source || !source->mNumberBuffers) return;
    const AudioBuffer *first = &source->mBuffers[0];
    if (!first->mData || !first->mDataByteSize) return;
    // An aggregate device may pack the tap's stereo signal differently.
    // Count channels per *buffer*, not per stream, in planar layouts.
    unsigned channels = first->mNumberChannels;
    if (!channels || channels > q->channels ||
        first->mDataByteSize % (channels * sizeof(float))) {
        atomic_store(&q->failed, true);
        return;
    }
    fifo_push_at(q, source, first->mDataByteSize / (channels * sizeof(float)), host_time);
}

void fifo_push(AudioFIFO *q, const AudioBufferList *source, unsigned frames) {
    fifo_push_at(q, source, frames, 0);
}

void fifo_push_at(AudioFIFO *q, const AudioBufferList *source, unsigned frames, uint64_t host_time) {
    if (!atomic_load(&q->enabled) || !frames || fifo_cancelled(q) || fifo_failed(q)) return;
    unsigned w = atomic_load_explicit(&q->write, memory_order_relaxed);
    unsigned slot = w % capacity;
    const bool packed = source->mNumberBuffers == 1 && source->mBuffers[0].mNumberChannels == q->channels;
    if (frames > limit || (!packed && source->mNumberBuffers != q->channels) ||
        w - atomic_load_explicit(&q->read, memory_order_acquire) >= capacity) {
        atomic_store(&q->failed, true);
        return;
    }
    for (unsigned c = 0; c < q->channels; ++c) {
        const AudioBuffer *b = &source->mBuffers[packed ? 0 : c];
        unsigned stride = packed ? q->channels : 1;
        if (!b->mData || b->mNumberChannels != stride || b->mDataByteSize < frames * sizeof(float) * stride) {
            atomic_store(&q->failed, true);
            return;
        }
        float *out = q->samples + (slot * q->channels + c) * limit;
        if (stride == 1) {
            memcpy(out, b->mData, frames * sizeof(float));
        } else {
            const float *input = b->mData;
            for (unsigned i = 0; i < frames; ++i) out[i] = input[stride * i + c];
        }
    }
    q->length[slot] = frames;
    q->host_time[slot] = host_time;
    atomic_store_explicit(&q->write, w + 1, memory_order_release);
}
// The studio accepts interleaved mono or stereo. Use the first pair of a
// multi-input interface. This function only runs on the consumer queue.
unsigned fifo_read_pcm(AudioFIFO *q, float *out, unsigned capacityFrames, uint64_t *host_time) {
    unsigned r = atomic_load_explicit(&q->read, memory_order_relaxed);
    if (atomic_load_explicit(&q->write, memory_order_acquire) == r) return 0;
    unsigned slot = r % capacity, frames = q->length[slot];
    if (!out || capacityFrames < frames) {
        atomic_store(&q->failed, true);
        return 0;
    }
    if (host_time) *host_time = q->host_time[slot];
    const float *left = q->samples + slot * q->channels * limit;
    if (q->channels == 1) {
        memcpy(out, left, frames * sizeof(float));
    } else {
        for (unsigned i = 0; i < frames; ++i) {
            out[i * 2] = left[i];
            out[i * 2 + 1] = left[limit + i];
        }
    }
    atomic_store_explicit(&q->read, r + 1, memory_order_release);
    return frames;
}
unsigned fifo_read(AudioFIFO *q, AudioBufferList *destination) {
    unsigned r = atomic_load_explicit(&q->read, memory_order_relaxed);
    if (atomic_load_explicit(&q->write, memory_order_acquire) == r) return 0;
    unsigned slot = r % capacity, frames = q->length[slot];
    if (destination->mNumberBuffers != q->channels) { atomic_store(&q->failed, true); return 0; }
    for (unsigned c = 0; c < q->channels; ++c) {
        AudioBuffer *b = &destination->mBuffers[c];
        if (!b->mData || b->mDataByteSize < frames * sizeof(float)) {
            atomic_store(&q->failed, true);
            return 0;
        }
        memcpy(b->mData, q->samples + (slot * q->channels + c) * limit, frames * sizeof(float));
    }
    atomic_store_explicit(&q->read, r + 1, memory_order_release);
    return frames;
}
