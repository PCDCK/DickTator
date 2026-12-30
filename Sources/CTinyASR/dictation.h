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
