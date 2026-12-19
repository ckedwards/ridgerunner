/*
 * Ridgerunner's: WebDriver's browser. Ladybird's WebDriver (ladybird-driver) starts an executable named `ladybird`
 * beside it for each session, with the arguments that connect it back to WebDriver. Installed under that name, this
 * starts the host beside it with those arguments instead, its socket connected to the app at RIDGE_BROWSER_SOCKET, so
 * the session's page is a view the app draws and WebDriver drives.
 */

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#if defined(__APPLE__)
#    include <mach-o/dyld.h>
#endif

static int fail(char const* what)
{
    fprintf(stderr, "ladybird (Ridgerunner's WebDriver shim): %s: %s\n", what, strerror(errno));
    return 1;
}

int main(int argc, char** argv)
{
    char const* path = getenv("RIDGE_BROWSER_SOCKET");
    if (!path || strlen(path) >= sizeof(sockaddr_un::sun_path)) {
        fprintf(stderr, "ladybird (Ridgerunner's WebDriver shim): RIDGE_BROWSER_SOCKET names no socket\n");
        return 1;
    }
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0)
        return fail("socket");
    sockaddr_un address {};
    address.sun_family = AF_UNIX;
    strcpy(address.sun_path, path);
    if (connect(fd, reinterpret_cast<sockaddr*>(&address), sizeof(address)) < 0)
        return fail(path);
    // The host reads its socket as fd 3, which must survive the exec.
    if (fd != 3) {
        if (dup2(fd, 3) < 0)
            return fail("dup2");
        close(fd);
    }
    if (fcntl(3, F_SETFD, 0) < 0)
        return fail("fcntl");

    char self[PATH_MAX];
#if defined(__APPLE__)
    uint32_t size = sizeof(self);
    if (_NSGetExecutablePath(self, &size) != 0)
        return fail("executable path");
#else
    ssize_t length = readlink("/proc/self/exe", self, sizeof(self) - 1);
    if (length < 0)
        return fail("/proc/self/exe");
    self[length] = '\0';
#endif
    char* slash = strrchr(self, '/');
    if (!slash)
        return fail("executable path");
    char host[PATH_MAX];
    snprintf(host, sizeof(host), "%.*s/zgx-ladybird-host", static_cast<int>(slash - self), self);

    // The app makes the page; WebDriver's initial about:blank would be a second one.
    char** arguments = static_cast<char**>(calloc(argc + 3, sizeof(char*)));
    int n = 0;
    arguments[n++] = host;
    arguments[n++] = const_cast<char*>("--zgx-socket");
    arguments[n++] = const_cast<char*>("3");
    for (int i = 1; i < argc; ++i) {
        if (strcmp(argv[i], "about:blank") != 0)
            arguments[n++] = argv[i];
    }
    arguments[n] = nullptr;
    execv(host, arguments);
    return fail(host);
}
