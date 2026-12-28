//! Minik clock and condition waits; unrelated unsupported operations retain explicit errors.
const std = @import("std");
const Io = std.Io;
extern fn herdr_minik_monotonic_ms() u64;
extern fn herdr_minik_realtime_seconds() u64;
extern fn herdr_minik_futex_wait(*const u32, u32, u64) void;
extern fn herdr_minik_futex_wake(*const u32, u32) void;

pub fn vtable() Io.VTable {
    var result = Io.failing.vtable.*;
    result.async = Io.noAsync;
    result.groupAsync = Io.noGroupAsync;
    result.recancel = recancel;
    result.swapCancelProtection = swapCancelProtection;
    result.checkCancel = checkCancel;
    result.now = now;
    result.clockResolution = clockResolution;
    result.futexWait = futexWait;
    result.futexWaitUncancelable = futexWaitUncancelable;
    result.futexWake = futexWake;
    return result;
}
fn recancel(_: ?*anyopaque) void {}
fn swapCancelProtection(_: ?*anyopaque, _: Io.CancelProtection) Io.CancelProtection {
    return .blocked;
}
fn checkCancel(_: ?*anyopaque) Io.Cancelable!void {}
fn now(_: ?*anyopaque, clock: Io.Clock) Io.Timestamp {
    switch (clock) {
        .awake, .boot => return .{ .nanoseconds = @as(i96, herdr_minik_monotonic_ms()) * std.time.ns_per_ms },
        .real => return .{ .nanoseconds = @as(i96, herdr_minik_realtime_seconds()) * std.time.ns_per_s },
        else => @panic("native Ghostty requested an unavailable non-monotonic clock"),
    }
}
fn clockResolution(_: ?*anyopaque, clock: Io.Clock) Io.Clock.ResolutionError!Io.Duration {
    return switch (clock) {
        .awake, .boot => .fromMilliseconds(1),
        .real => .fromSeconds(1),
        else => error.ClockUnavailable,
    };
}
fn timeoutNs(timeout: Io.Timeout) u64 {
    return switch (timeout) {
        .none => std.math.maxInt(u64),
        .duration => |duration| @intCast(@max(0, duration.raw.toNanoseconds())),
        .deadline => |deadline| @intCast(@max(0, deadline.raw.nanoseconds -
            now(null, deadline.clock).nanoseconds)),
    };
}
fn futexWait(_: ?*anyopaque, pointer: *const u32, expected: u32, timeout: Io.Timeout) Io.Cancelable!void {
    herdr_minik_futex_wait(pointer, expected, timeoutNs(timeout));
}
fn futexWaitUncancelable(_: ?*anyopaque, pointer: *const u32, expected: u32) void {
    herdr_minik_futex_wait(pointer, expected, std.math.maxInt(u64));
}
fn futexWake(_: ?*anyopaque, pointer: *const u32, count: u32) void {
    herdr_minik_futex_wake(pointer, count);
}
