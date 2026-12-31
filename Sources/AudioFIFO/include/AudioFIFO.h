#pragma once
#include <CoreAudio/CoreAudioTypes.h>
#include <stdbool.h>
#include <stdint.h>

// Single audio tap producer, single recognition consumer. Never wait for space.
typedef struct AudioFIFO AudioFIFO;
AudioFIFO *fifo_create(unsigned channels);
void fifo_destroy(AudioFIFO *q);
// Optional startup gate. Set before starting a producer. Disabled queues
// discard whole packets without copying audio into the ring.
void fifo_enable(AudioFIFO *q, bool enabled);
void fifo_push(AudioFIFO *q, const AudioBufferList *source, unsigned frames);
void fifo_push_at(AudioFIFO *q, const AudioBufferList *source, unsigned frames, uint64_t host_time);
// Derive the frame count from an aggregate device's actual float buffers.
void fifo_push_tap(AudioFIFO *q, const AudioBufferList *source, uint64_t host_time);
unsigned fifo_read(AudioFIFO *q, AudioBufferList *destination);
// Destination must hold capacityFrames * min(channels, 2) floats.
unsigned fifo_read_pcm(AudioFIFO *q, float *out, unsigned capacityFrames, uint64_t *host_time);
bool fifo_failed(AudioFIFO *q);
void fifo_cancel(AudioFIFO *q);
bool fifo_cancelled(AudioFIFO *q);
unsigned fifo_count(AudioFIFO *q);
