// The Rust part of Crosswave for iOS. Texts are UTF-8. Free each text from here with crosswave_string_free.
#ifndef CROSSWAVE_H
#define CROSSWAVE_H

#include <stdbool.h>
#include <stdint.h>

#pragma clang assume_nonnull begin

/// What went wrong since the last call, for a bug report. Empty if nothing did.
char *_Nullable crosswave_error(void);
void crosswave_string_free(char *_Nullable text);

/// One import at a time. Call it with 1 before the import, with 2 to cancel it and with 0 to ask.
/// Returns the progress in percent, or -1 after canceling.
int32_t crosswave_progress(int32_t action);

/// Makes wave.cwpack in `folder` from the update file. Takes seconds, so do not call it on the main thread.
/// Returns an empty text, or what to tell the user. A failed import leaves an earlier pack as it was.
char *_Nullable crosswave_import(const char *update, const char *folder);

/// Draws into the EAGLContext that was current when it was made. Only one thread may use a player at a time.
typedef struct crosswave_player crosswave_player;

/// Returns null if the pack or the graphics chip does not fit. Then crosswave_error says why.
crosswave_player *_Nullable crosswave_player_new(const char *pack);

/// Call it before the first image and after each change. `settings` is the text of a settings file. Empty means defaults.
void crosswave_player_start(crosswave_player *player, const char *settings, bool low_power, int32_t width, int32_t height);

/// Draws into `framebuffer` if an image is due. `date` has the digits YYYYMMDD, and `second` counts from midnight.
/// Returns 1 for a new image, 0 if none is due and -1 if it failed.
int32_t crosswave_player_draw(crosswave_player *player, uint32_t framebuffer, uint64_t nanoseconds, int32_t date,
                              int32_t second, float refresh_rate);

/// Call it when the picture disappears. crosswave_player_start brings it back.
void crosswave_player_stop(crosswave_player *player);

/// The names in OpenGL ES go away with the context.
void crosswave_player_free(crosswave_player *player);

#pragma clang assume_nonnull end

#endif
