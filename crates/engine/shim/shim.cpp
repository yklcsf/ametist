// The few whisper.cpp calls the engine needs, behind plain C functions.
//
// The headers are from the same whisper.cpp version as the libraries, so the
// compiler keeps the structures right. The libraries are loaded by hand: the
// set for graphics cards does not load on a computer without Vulkan, and then
// the engine falls back to the other one.

#include <windows.h>

#include <algorithm>
#include <cstring>
#include <vector>

#include <whisper.h>

namespace {

#define FUNCTIONS(X)                          \
    X(whisper_version)                        \
    X(whisper_log_set)                        \
    X(whisper_context_default_params)         \
    X(whisper_init_from_file_with_params)     \
    X(whisper_full_default_params)            \
    X(whisper_full)                           \
    X(whisper_full_n_segments)                \
    X(whisper_full_n_tokens)                  \
    X(whisper_full_get_token_data)            \
    X(whisper_token_to_str)                   \
    X(whisper_token_eot)                      \
    X(whisper_pcm_to_mel)                     \
    X(whisper_lang_auto_detect)               \
    X(whisper_lang_max_id)                    \
    X(whisper_lang_str)                       \
    X(whisper_vad_default_params)             \
    X(whisper_vad_default_context_params)     \
    X(whisper_vad_init_from_file_with_params) \
    X(whisper_vad_segments_from_samples)      \
    X(whisper_vad_segments_n_segments)        \
    X(whisper_vad_segments_get_segment_t0)    \
    X(whisper_vad_segments_get_segment_t1)    \
    X(whisper_vad_free_segments)

struct {
#define DECLARE(name) decltype(&::name) name;
    FUNCTIONS(DECLARE)
#undef DECLARE
} api;

constexpr char VERSION[] = "1.9.6";

whisper_context * model;
whisper_vad_context * vad;
int threads;

void quiet(ggml_log_level, const char *, void *) {}

}  // namespace

extern "C" {

bool shim_load(const wchar_t * library, int thread_count) {
    HMODULE dll = LoadLibraryExW(library, nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
    if (!dll) return false;
#define RESOLVE(name) \
    if (!(api.name = reinterpret_cast<decltype(api.name)>(GetProcAddress(dll, #name)))) return false;
    FUNCTIONS(RESOLVE)
#undef RESOLVE
    // Another version may lay out its structures differently.
    if (std::strncmp(api.whisper_version(), VERSION, std::strlen(VERSION)) != 0) return false;
    threads = thread_count;
    api.whisper_log_set(quiet, nullptr);
    return true;
}

bool shim_open(const char * model_path, const char * vad_path, bool gpu) {
    auto params = api.whisper_context_default_params();
    params.use_gpu = gpu;
    model = api.whisper_init_from_file_with_params(model_path, params);
    auto vad_params = api.whisper_vad_default_context_params();
    vad_params.n_threads = threads;
    vad_params.use_gpu = false;
    if (model && !vad) vad = api.whisper_vad_init_from_file_with_params(vad_path, vad_params);
    return model && vad;
}

// Calls `found` with the start and end of each stretch of speech, in hundredths of a second.
bool shim_speech(const float * samples, int count, void (*found)(void *, float, float), void * user) {
    auto params = api.whisper_vad_default_params();
    params.min_speech_duration_ms = 150;
    params.min_silence_duration_ms = 250;
    params.speech_pad_ms = 150;
    params.max_speech_duration_s = 28;
    auto * segments = api.whisper_vad_segments_from_samples(vad, params, samples, count);
    if (!segments) return false;
    for (int i = 0; i < api.whisper_vad_segments_n_segments(segments); i++) {
        found(user, api.whisper_vad_segments_get_segment_t0(segments, i),
              api.whisper_vad_segments_get_segment_t1(segments, i));
    }
    api.whisper_vad_free_segments(segments);
    return true;
}

int shim_language_count() { return api.whisper_lang_max_id() + 1; }

const char * shim_language_code(int id) { return api.whisper_lang_str(id); }

// Adds the probability of each language to `scores`.
bool shim_language(const float * samples, int count, float * scores) {
    if (api.whisper_pcm_to_mel(model, samples, count, threads) != 0) return false;
    std::vector<float> found(shim_language_count());
    if (api.whisper_lang_auto_detect(model, 0, threads, found.data()) < 0) return false;
    std::transform(found.begin(), found.end(), scores, scores, [](float a, float b) { return a + b; });
    return true;
}

// Calls `token` for each piece of text with its times in hundredths of a second.
bool shim_transcribe(const float * samples, int count, const char * language, const char * prompt,
                     void (*token)(void *, const char *, long long, long long), void * user) {
    auto params = api.whisper_full_default_params(WHISPER_SAMPLING_BEAM_SEARCH);
    params.n_threads = threads;
    params.language = language;
    params.initial_prompt = prompt;
    params.token_timestamps = true;
    // One wrong sentence would otherwise repeat itself for the rest of the recording.
    params.no_context = true;
    params.suppress_nst = true;
    params.print_progress = false;
    params.print_timestamps = false;
    if (api.whisper_full(model, params, samples, count) != 0) return false;
    const auto end_of_text = api.whisper_token_eot(model);
    for (int s = 0; s < api.whisper_full_n_segments(model); s++) {
        for (int t = 0; t < api.whisper_full_n_tokens(model, s); t++) {
            const auto data = api.whisper_full_get_token_data(model, s, t);
            // Everything from here on is a mark, not text.
            if (data.id >= end_of_text) continue;
            token(user, api.whisper_token_to_str(model, data.id), data.t0, data.t1);
        }
    }
    return true;
}
}
