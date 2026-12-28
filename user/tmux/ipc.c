/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <limits.h>
#include <minik-pty.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static ssize_t fail(int error) { errno = error; return -1; }
static ssize_t vector_length(const struct iovec *iov, size_t count) {
    if (count > 16) return fail(EINVAL);
    if (!iov && count) return fail(EFAULT);
    size_t total = 0;
    for (size_t i = 0; i < count; ++i) {
        if (!iov[i].iov_base && iov[i].iov_len) return fail(EFAULT);
        if (iov[i].iov_len > (size_t)LONG_MAX - total) return fail(EINVAL);
        total += iov[i].iov_len;
    }
    return total > 4096 ? 4096 : (ssize_t)total;
}
static void gather(unsigned char *bytes, const struct iovec *iov, size_t count, size_t size) {
    for (size_t i = 0; i < count && size; ++i) {
        size_t part = iov[i].iov_len < size ? iov[i].iov_len : size;
        memcpy(bytes, iov[i].iov_base, part);
        bytes += part; size -= part;
    }
}
static void scatter(const unsigned char *bytes, const struct iovec *iov, size_t count, size_t size) {
    for (size_t i = 0; i < count && size; ++i) {
        size_t part = iov[i].iov_len < size ? iov[i].iov_len : size;
        memcpy(iov[i].iov_base, bytes, part);
        bytes += part; size -= part;
    }
}
int socketpair(int domain, int type, int protocol, int fds[2]) {
    if (domain != AF_UNIX) return fail(EAFNOSUPPORT);
    if (type != SOCK_STREAM || protocol) return fail(ENOTSUP);
    return minik_local_pair(fds);
}
ssize_t writev(int fd, const struct iovec *iov, int count) {
    unsigned char bytes[4096];
    if (count < 0) return fail(EINVAL);
    ssize_t size = vector_length(iov, count);
    if (size < 0) return -1;
    gather(bytes, iov, count, size);
    return write(fd, bytes, size);
}
ssize_t readv(int fd, const struct iovec *iov, int count) {
    unsigned char bytes[4096];
    if (count < 0) return fail(EINVAL);
    ssize_t size = vector_length(iov, count);
    if (size < 0) return -1;
    ssize_t result = read(fd, bytes, size);
    if (result > size) return fail(EIO);
    if (result > 0) scatter(bytes, iov, count, result);
    return result;
}
static int send_control(const struct msghdr *message, struct minik_local_message *native) {
    if (!message->msg_control && message->msg_controllen) return fail(EFAULT);
    size_t offset = 0;
    while (offset < message->msg_controllen) {
        size_t remaining = message->msg_controllen - offset;
        if (remaining < sizeof(struct cmsghdr)) return fail(EINVAL);
        struct cmsghdr header;
        const unsigned char *control = (const unsigned char *)message->msg_control + offset;
        memcpy(&header, control, sizeof(header));
        if (header.cmsg_len < CMSG_LEN(0) || header.cmsg_len > remaining) return fail(EINVAL);
        if (header.cmsg_level != SOL_SOCKET || header.cmsg_type != SCM_RIGHTS)
            return fail(ENOTSUP);
        size_t payload = header.cmsg_len - CMSG_LEN(0);
        if (payload % sizeof(int)) return fail(EINVAL);
        size_t count = payload / sizeof(int);
        if (count > 4 - native->count) return fail(EMSGSIZE);
        for (size_t i = 0; i < count; ++i) {
            int fd;
            memcpy(&fd, control + CMSG_LEN(0) + i * sizeof(fd), sizeof(fd));
            if (fd < 0) return fail(EBADF);
            native->rights[native->count++] = fd;
        }
        size_t step = CMSG_ALIGN(header.cmsg_len);
        if (step < header.cmsg_len) return fail(EINVAL);
        offset += step < remaining ? step : remaining;
    }
    return 0;
}
ssize_t sendmsg(int fd, const struct msghdr *message, int flags) {
    unsigned char bytes[4096];
    if (!message) return fail(EFAULT);
    if (flags & ~MSG_NOSIGNAL || message->msg_name || message->msg_namelen)
        return fail(ENOTSUP);
    ssize_t size = vector_length(message->msg_iov, message->msg_iovlen);
    if (size < 0) return -1;
    struct minik_local_message native = {.buffer = (uintptr_t)bytes, .length = size};
    if (send_control(message, &native) < 0) return -1;
    if (native.count && !size) return fail(EINVAL);
    gather(bytes, message->msg_iov, message->msg_iovlen, size);
    ssize_t result = minik_local_send(fd, &native);
    return result > size ? fail(EIO) : result;
}
ssize_t recvmsg(int fd, struct msghdr *message, int flags) {
    unsigned char bytes[4096];
    if (!message) return fail(EFAULT);
    if (flags || message->msg_name || message->msg_namelen) return fail(ENOTSUP);
    if (!message->msg_control && message->msg_controllen) return fail(EFAULT);
    ssize_t size = vector_length(message->msg_iov, message->msg_iovlen);
    if (size < 0) return -1;
    size_t capacity = message->msg_controllen < CMSG_LEN(0) ? 0 :
        (message->msg_controllen - CMSG_LEN(0)) / sizeof(int);
    if (capacity > 4) capacity = 4;
    struct minik_local_message native = {
        .buffer = (uintptr_t)bytes, .length = size, .count = capacity
    };
    ssize_t result = minik_local_recv(fd, &native);
    if (result < 0) return -1;
    int invalid = result > size || native.count > capacity || (!result && native.count);
    for (size_t i = 0; i < native.count && i < 4; ++i)
        if (native.rights[i] >= 16) invalid = 1;
    if (invalid) {
        for (size_t i = 0; i < native.count && i < 4; ++i)
            if (native.rights[i] < 16) close(native.rights[i]);
        return fail(EIO);
    }
    size_t control_size = 0;
    if (native.count) {
        control_size = CMSG_LEN(native.count * sizeof(int));
        struct cmsghdr header = {
            .cmsg_len = control_size, .cmsg_level = SOL_SOCKET, .cmsg_type = SCM_RIGHTS
        };
        memcpy(message->msg_control, &header, sizeof(header));
        for (size_t i = 0; i < native.count; ++i) {
            int received = native.rights[i];
            memcpy((unsigned char *)message->msg_control + CMSG_LEN(0) + i * sizeof(int),
                   &received, sizeof(received));
        }
    }
    if (result) scatter(bytes, message->msg_iov, message->msg_iovlen, result);
    message->msg_controllen = control_size;
    message->msg_namelen = 0;
    message->msg_flags = 0;
    return result;
}
