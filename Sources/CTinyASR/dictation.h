#pragma once
#include <stdbool.h>
#include "../../Vendor/tinyasr/include/tinyasr.h"

// The model must outlive every session. Calls on a session must be serialized.
// Returned UTF-8 pointers are owned by the session until its next call or free.
typedef struct dictation_session dictation_session;
bool dictation_matches_model(const char *name, const char *sha256);
dictation_session *dictation_new(const tinyasr_models *model, const char *language, bool prime);
// Returns false on error. On success, a null preview means no change.
bool dictation_push(dictation_session *session, const float *pcm, size_t count, const char **preview);
const char *dictation_finish(dictation_session *session);
void dictation_free(dictation_session *session);

// The Swift object owns the studio handle through its last capture callback.
// Every returned string (including an error) must be freed with studio_string_free.
typedef struct studio_handle studio_handle;
studio_handle *studio_start(const char *config, const char *resources, char **error);
bool studio_feed(const studio_handle *, size_t track, uint32_t rate, size_t channels,
                 const float *pcm, size_t count, uint64_t first_age_ns);
char *studio_snapshot(const studio_handle *);
char *studio_cues(const studio_handle *, const char *query);
char *studio_audio_tracks(const char *path, char **error);
char *studio_text(const studio_handle *, bool translated);
char *studio_export(const studio_handle *, const char *folder);
char *studio_revise(const studio_handle *, const char *json, const char *folder);
// Poll from one thread until done. Free to cancel or after the terminal poll.
typedef struct studio_suggestions studio_suggestions;
studio_suggestions *studio_suggest(const studio_handle *, const char *root, const char *json, char **error);
char *studio_suggestions_poll(studio_suggestions *);
void studio_suggestions_free(studio_suggestions *);
bool studio_set_gain(const studio_handle *, size_t track, uint16_t percent);
void studio_pause(const studio_handle *, bool paused);
void studio_stop(const studio_handle *, const char *error);
void studio_free(studio_handle *);
void studio_string_free(char *value);

// Independent, single-owner reader for completed recordings and files.
// Track -1 plays the mix. Read returns frames of stereo 48 kHz float PCM,
// zero at end, or -1 on error. The capacity is specified in samples.
typedef struct studio_player studio_player;
studio_player *studio_player_new(const studio_handle *, uint64_t start_ms, int32_t track, char **error);
int32_t studio_player_read(studio_player *, float *buffer, size_t samples);
void studio_player_free(studio_player *);
