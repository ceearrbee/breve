// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Test probe of the AppImage, never part of it. smoke.sh puts it in a copy of the
// AppDir (as bin/desktopprobe) and runs it through the bundled libraries, thus it
// checks the desktop features that Breve uses. Each command prints lines that
// smoke.sh reads, and it ends with status 0 when it passes.
//
//   pictures FILE...  decode each file through gdk-pixbuf, as Breve does.
//                     OK <file>: <w>x<h> static|animated, or FAIL <file>: <reason>.
//                     With PROBE_LOADERS=1, then one line for each running glycin
//                     loader: LOADER <name> sandboxed=yes|no ... A loader is
//                     sandboxed when it runs in a user namespace and a pid
//                     namespace of its own, under a seccomp filter, with
//                     no_new_privs set. This is the state that bubblewrap and
//                     glycin make, thus the line shows the sandbox itself.
//   spell [LANG]      check words through libspelling (src/chat/spellcheck.rs).
//   fonts             match fonts through fontconfig: a color emoji font must
//                     be found.
//   sound FILE        play an Ogg Vorbis cue through playbin3 and run the
//                     recorder chain of Breve (src/chat/voice/recorder.rs) on it.
//   settings set N|get  write or read the window width in GSettings.
//   launch DESKTOP URI  start the application of DESKTOP through GIO, as "Open in
//                     another app" does.
#define G_SETTINGS_ENABLE_BACKEND
#include <dirent.h>
#include <limits.h>
#include <fontconfig/fontconfig.h>
#include <gdk-pixbuf/gdk-pixbuf.h>
#include <gio/gdesktopappinfo.h>
#include <gio/gio.h>
#include <gio/gsettingsbackend.h>
#include <gst/gst.h>
#include <libspelling.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// ---- pictures --------------------------------------------------------------

static gboolean status_field(const char *pid, const char *key, char *out, size_t size) {
    char path[64], line[256];
    snprintf(path, sizeof path, "/proc/%s/status", pid);
    FILE *file = fopen(path, "r");
    if (!file)
        return FALSE;
    size_t length = strlen(key);
    out[0] = 0;
    while (fgets(line, sizeof line, file)) {
        if (strncmp(line, key, length) == 0 && line[length] == ':') {
            char *value = line + length + 1;
            while (*value == ' ' || *value == '\t')
                value++;
            value[strcspn(value, "\n")] = 0;
            snprintf(out, size, "%s", value);
            break;
        }
    }
    fclose(file);
    return TRUE;
}

static void namespace_of(const char *pid, const char *kind, char *out, size_t size) {
    char path[96];
    snprintf(path, sizeof path, "/proc/%s/ns/%s", pid, kind);
    ssize_t length = readlink(path, out, size - 1);
    if (length < 0)
        snprintf(out, size, "?");
    else
        out[length] = 0;
}

// The loader that a process runs: the argument before --dbus-fd, without its
// folder. False for any other process.
static gboolean loader_name(const char *pid, char *out, size_t size) {
    char path[sizeof "/proc//cmdline" + NAME_MAX], buffer[4096];
    snprintf(path, sizeof path, "/proc/%s/cmdline", pid);
    FILE *file = fopen(path, "r");
    if (!file)
        return FALSE;
    size_t length = fread(buffer, 1, sizeof buffer - 1, file);
    fclose(file);
    buffer[length] = 0;
    const char *previous = NULL;
    for (size_t at = 0; at < length; at += strlen(buffer + at) + 1) {
        if (strcmp(buffer + at, "--dbus-fd") == 0 && previous) {
            const char *slash = strrchr(previous, '/');
            snprintf(out, size, "%s", slash ? slash + 1 : previous);
            return strncmp(out, "glycin-", 7) == 0;
        }
        previous = buffer + at;
    }
    return FALSE;
}

static void report_loaders(void) {
    char user[64], pidns[64];
    namespace_of("self", "user", user, sizeof user);
    namespace_of("self", "pid", pidns, sizeof pidns);
    DIR *proc = opendir("/proc");
    struct dirent *entry;
    int found = 0;
    while ((entry = readdir(proc))) {
        char name[64];
        if (entry->d_name[0] < '1' || entry->d_name[0] > '9' || !loader_name(entry->d_name, name, sizeof name))
            continue;
        // Bubblewrap holds the same arguments as the loader that it starts.
        char comm[64];
        status_field(entry->d_name, "Name", comm, sizeof comm);
        if (strcmp(comm, "bwrap") == 0)
            continue;
        char seccomp[16], nonewprivs[16], other_user[64], other_pid[64];
        status_field(entry->d_name, "Seccomp", seccomp, sizeof seccomp);
        status_field(entry->d_name, "NoNewPrivs", nonewprivs, sizeof nonewprivs);
        namespace_of(entry->d_name, "user", other_user, sizeof other_user);
        namespace_of(entry->d_name, "pid", other_pid, sizeof other_pid);
        gboolean own_user = strcmp(user, other_user) != 0;
        gboolean own_pid = strcmp(pidns, other_pid) != 0;
        gboolean sandboxed = own_user && own_pid && strcmp(seccomp, "2") == 0 && strcmp(nonewprivs, "1") == 0;
        printf("LOADER %s sandboxed=%s userns=%s pidns=%s seccomp=%s nonewprivs=%s\n", name,
               sandboxed ? "yes" : "no", own_user ? "DIFFERENT" : "same", own_pid ? "DIFFERENT" : "same",
               seccomp, nonewprivs);
        found++;
    }
    closedir(proc);
    if (!found)
        printf("LOADER none found\n");
}

static int pictures(int count, char **files) {
    int failed = 0;
    for (int i = 0; i < count; i++) {
        gchar *data = NULL;
        gsize length = 0;
        GError *error = NULL;
        if (!g_file_get_contents(files[i], &data, &length, &error)) {
            printf("FAIL %s: %s\n", files[i], error->message);
            failed++;
            continue;
        }
        GdkPixbufLoader *loader = gdk_pixbuf_loader_new();
        gboolean good = gdk_pixbuf_loader_write(loader, (const guchar *)data, length, &error);
        if (good)
            good = gdk_pixbuf_loader_close(loader, &error);
        else
            gdk_pixbuf_loader_close(loader, NULL);
        GdkPixbufAnimation *animation = good ? gdk_pixbuf_loader_get_animation(loader) : NULL;
        GdkPixbuf *pixbuf = good ? gdk_pixbuf_loader_get_pixbuf(loader) : NULL;
        if (good && !pixbuf && animation)
            pixbuf = gdk_pixbuf_animation_get_static_image(animation);
        if (!pixbuf) {
            printf("FAIL %s: %s\n", files[i], error ? error->message : "no picture");
            failed++;
        } else {
            printf("OK %s: %dx%d %s\n", files[i], gdk_pixbuf_get_width(pixbuf), gdk_pixbuf_get_height(pixbuf),
                   animation && !gdk_pixbuf_animation_is_static_image(animation) ? "animated" : "static");
        }
        g_clear_error(&error);
        g_object_unref(loader);
        g_free(data);
    }
    if (g_getenv("PROBE_LOADERS"))
        report_loaders();
    return failed ? 1 : 0;
}

// ---- spell -----------------------------------------------------------------

/* A word that the dictionary must refuse. */
static const char MISSPELLED[] = "speling"; // spellchecker:disable-line

static int spell(const char *language) {
    SpellingProvider *provider = spelling_provider_get_default();
    printf("PROVIDER %s\n", provider ? spelling_provider_get_display_name(provider) : "none");
    if (provider) {
        GListModel *languages = spelling_provider_list_languages(provider);
        printf("LANGUAGES %u\n", languages ? g_list_model_get_n_items(languages) : 0);
    }
    SpellingChecker *checker = spelling_checker_get_default();
    spelling_checker_set_language(checker, language);
    const char *set = spelling_checker_get_language(checker);
    printf("LANGUAGE %s\n", set ? set : "none");
    gboolean word = spelling_checker_check_word(checker, "hello", -1);
    gboolean typo = spelling_checker_check_word(checker, MISSPELLED, -1);
    printf("WORD hello %s\n", word ? "ok" : "MISSPELLED");
    printf("WORD %s %s\n", MISSPELLED, typo ? "ok" : "MISSPELLED");
    if (!typo) {
        char **corrections = spelling_checker_list_corrections(checker, MISSPELLED);
        printf("CORRECTIONS");
        for (int i = 0; corrections && corrections[i] && i < 3; i++)
            printf(" %s", corrections[i]);
        printf("\n");
        g_strfreev(corrections);
    }
    gboolean works = word && !typo;
    printf("RESULT spellcheck %s\n", works ? "works" : "NOT working");
    return works ? 0 : 1;
}

// ---- fonts -----------------------------------------------------------------

static gboolean match_font(const char *family) {
    FcPattern *pattern = FcPatternCreate();
    FcPatternAddString(pattern, FC_FAMILY, (const FcChar8 *)family);
    FcConfigSubstitute(NULL, pattern, FcMatchPattern);
    FcDefaultSubstitute(pattern);
    FcResult result;
    FcPattern *match = FcFontMatch(NULL, pattern, &result);
    FcChar8 *name = NULL, *file = NULL;
    FcBool color = FcFalse;
    if (match) {
        FcPatternGetString(match, FC_FAMILY, 0, &name);
        FcPatternGetString(match, FC_FILE, 0, &file);
        FcPatternGetBool(match, FC_COLOR, 0, &color);
    }
    printf("MATCH %s -> %s (%s) color=%s\n", family, name ? (char *)name : "none", file ? (char *)file : "-",
           color ? "yes" : "no");
    FcPatternDestroy(pattern);
    if (match)
        FcPatternDestroy(match);
    return color;
}

static int fonts(void) {
    FcInit();
    FcConfig *config = FcConfigGetCurrent();
    int files = 0;
    FcStrList *list = FcConfigGetConfigFiles(config);
    while (FcStrListNext(list))
        files++;
    FcFontSet *set = FcConfigGetFonts(config, FcSetSystem);
    printf("CONFIGFILES %d\nFONTS %d\n", files, set ? set->nfont : 0);
    match_font("sans-serif");
    match_font("monospace");
    gboolean emoji = match_font("emoji");
    printf("RESULT color emoji %s\n", emoji ? "found" : "NOT found");
    return emoji ? 0 : 1;
}

// ---- sound -----------------------------------------------------------------

static gboolean run_pipeline(const char *description, const char *name) {
    GError *error = NULL;
    GstElement *pipeline = gst_parse_launch(description, &error);
    if (!pipeline) {
        printf("PIPELINE %s: parse failed: %s\n", name, error->message);
        return FALSE;
    }
    gst_element_set_state(pipeline, GST_STATE_PLAYING);
    GstBus *bus = gst_element_get_bus(pipeline);
    GstMessage *message = gst_bus_timed_pop_filtered(bus, 20 * GST_SECOND, GST_MESSAGE_EOS | GST_MESSAGE_ERROR);
    gboolean done = message && GST_MESSAGE_TYPE(message) == GST_MESSAGE_EOS;
    if (message && GST_MESSAGE_TYPE(message) == GST_MESSAGE_ERROR) {
        GError *failure = NULL;
        gst_message_parse_error(message, &failure, NULL);
        printf("PIPELINE %s: error: %s\n", name, failure->message);
    } else {
        printf("PIPELINE %s: %s\n", name, done ? "reached EOS" : "timed out");
    }
    gst_element_set_state(pipeline, GST_STATE_NULL);
    return done;
}

static int sound(const char *file) {
    gst_init(NULL, NULL);
    // The elements that the cues and the recorder need. pulsesink and pulsesrc
    // carry the sound to the sound server of the machine.
    const char *elements[] = {"playbin3", "oggdemux", "vorbisdec", "opusenc", "oggmux", "level", "audioconvert",
                              "audioresample", "pulsesink", "pulsesrc", NULL};
    int missing = 0;
    for (int i = 0; elements[i]; i++) {
        gboolean found = gst_element_factory_find(elements[i]) != NULL;
        printf("ELEMENT %s %s\n", elements[i], found ? "yes" : "NO");
        if (!found)
            missing++;
    }
    char description[1024];
    snprintf(description, sizeof description, "playbin3 uri=file://%s audio-sink=fakesink video-sink=fakesink", file);
    gboolean cue = run_pipeline(description, "cue (playbin3)");
    snprintf(description, sizeof description,
             "filesrc location=%s ! oggdemux ! vorbisdec ! audioconvert ! audioresample "
             "! audio/x-raw,channels=1,rate=48000 ! level interval=100000000 post-messages=true "
             "! opusenc bitrate=24000 ! oggmux ! filesink location=/tmp/desktopprobe-recording.ogg",
             file);
    gboolean recording = run_pipeline(description, "recorder chain (Opus in Ogg)");
    gboolean works = !missing && cue && recording;
    printf("RESULT sound %s\n", works ? "works" : "NOT working");
    return works ? 0 : 1;
}

// ---- settings --------------------------------------------------------------

static int settings(int count, char **arguments) {
    printf("BACKEND %s\n", G_OBJECT_TYPE_NAME(g_settings_backend_get_default()));
    GSettings *settings = g_settings_new("io.github.ceearrbee.Breve");
    if (count > 1 && strcmp(arguments[0], "set") == 0) {
        g_settings_set_int(settings, "window-width", atoi(arguments[1]));
        g_settings_sync();
        printf("SET %s\n", arguments[1]);
    } else {
        printf("GET %d\n", g_settings_get_int(settings, "window-width"));
    }
    return 0;
}

// ---- launch ----------------------------------------------------------------

static int launch(const char *desktop, const char *uri) {
    GDesktopAppInfo *info = g_desktop_app_info_new_from_filename(desktop);
    if (!info) {
        printf("LAUNCH failed: no desktop file\n");
        return 1;
    }
    GList *uris = g_list_append(NULL, (gpointer)uri);
    GError *error = NULL;
    gboolean launched = g_app_info_launch_uris(G_APP_INFO(info), uris, NULL, &error);
    printf("LAUNCH %s %s\n", launched ? "ok" : "failed", error ? error->message : "");
    g_usleep(1500000);
    return launched ? 0 : 1;
}

int main(int argc, char **argv) {
    const char *command = argc > 1 ? argv[1] : "";
    if (strcmp(command, "pictures") == 0)
        return pictures(argc - 2, argv + 2);
    if (strcmp(command, "spell") == 0)
        return spell(argc > 2 ? argv[2] : "en_US");
    if (strcmp(command, "fonts") == 0)
        return fonts();
    if (strcmp(command, "sound") == 0 && argc > 2)
        return sound(argv[2]);
    if (strcmp(command, "settings") == 0)
        return settings(argc - 2, argv + 2);
    if (strcmp(command, "launch") == 0 && argc > 3)
        return launch(argv[2], argv[3]);
    fprintf(stderr, "usage: desktopprobe pictures FILE... | spell [LANG] | fonts | sound FILE | settings set N|get | launch DESKTOP URI\n");
    return 2;
}
