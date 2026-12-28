#!/usr/bin/env python3
"""Exercise the separate native local Herdr unit in private 128 MiB guests."""
import argparse
import hashlib
import json
from smoke import Minik, ROOT, contains, free_pages


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--no-rdrand", action="store_true")
    args = parser.parse_args()
    iso = ROOT / "build/herdr-local.iso"
    guest = Minik(network=False, cpus=args.cpus, iso=iso,
                  cpu="qemu64,+nx,-rdrand" if args.no_rdrand else "qemu64,+nx,+rdrand")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        identity = json.loads((ROOT / "build/herdr-local-native/identity.json").read_text())
        if args.no_rdrand:
            for _ in range(3):
                contains(guest.command("probe rng-unavailable", timeout=60),
                         "MINIK_HERDR_LOCAL_RANDOM_UNAVAILABLE no_fallback empty_ok")
                assert free_pages(guest.command("mem")) == baseline, "RNG failure leaked guest pages"
            guest.halt()
            print(json.dumps({"result": "PASS", "cpus": args.cpus, "memory_mib": 128,
                              "hardware_randomness": "unavailable",
                              "free_pages_before_and_after": baseline,
                              "iso_sha256": hashlib.sha256(iso.read_bytes()).hexdigest()}))
            return
        for _ in range(3):
            output = guest.command("probe", timeout=60)
            contains(output, "MINIK_HERDR_LOCAL_FS")
            contains(output, "MINIK_HERDR_LOCAL_PRIVATE atomic600 recursive700 nooverwrite retained_fd foreign_denial lock")
            contains(output, "MINIK_HERDR_LOCAL_CODEC utf8 empty case actual_child sha256_elf ram4096 empty_digest io_errors")
            contains(output, "MINIK_HERDR_LOCAL_OBSERVE actual_argv_env_cwd birth_boot descendant_sweep runtime_protection rename")
            contains(output, "MINIK_HERDR_LOCAL_SERVICE orphan_session null_stdio clean_env reaper_cleanup")
            contains(output, "MINIK_HERDR_LOCAL_EXEC async16k nonreaping_exit wait255 groupkill cancel_cleanup")
            contains(output, f"MINIK_HERDR_LOCAL_BUILD elf-sha256:{identity['elf_sha256']}")
            contains(output, "MINIK_HERDR_LOCAL_METADATA actual_parent loaded_elf_hash graceful_term")
            contains(output, "MINIK_HERDR_LOCAL_RESUME_SECURITY retained_fd_validation owner_private real_uid")
            contains(output, "MINIK_HERDR_LOCAL_BRIDGE actual_command opaque_arg empty_quote_utf8 display_absence configured_identity")
            contains(output, "MINIK_HERDR_LOCAL_NAMESPACE no_file_deletion fd_lifetime exact128 peer_uid")
            contains(output, "MINIK_HERDR_LOCAL_HOLDERS real_markers sorted bind fd_lock stale_rebind replacement_guard rollback atomic_publish")
            contains(output, "MINIK_HERDR_LOCAL_RANDOM native65 custom_getrandom chunks")
            contains(output, "MINIK_HERDR_LOCAL_SHELL command_mode counted_utf8 empty pipe binary tail_status no_prompt tty_preserved")
            contains(output, "MINIK_HERDR_LOCAL_PROCESS")
            contains(output, "MINIK_HERDR_LOCAL_PIPE_TTY")
            contains(output, "MINIK_HERDR_LOCAL_HALF_CLOSE")
            contains(output, "MINIK_HERDR_LOCAL_IPC")
            contains(output, "MINIK_HERDR_LOCAL_CONSOLE raw bytes geometry restore notifications pipe")
            contains(output, "MINIK_HERDR_LOCAL_GENERIC env clear unset cwd relative_exec session no_parent_mutation")
            contains(output, "MINIK_HERDR_LOCAL_PASS")
            assert free_pages(guest.command("mem")) == baseline, "local unit leaked guest pages"
            contains(guest.command("probe abort", timeout=60), "MINIK_HERDR_LOCAL_ABORT")
            assert free_pages(guest.command("mem")) == baseline, "local panic leaked guest pages"
        guest.halt()
        print(json.dumps({"result": "PASS", "cpus": args.cpus, "memory_mib": 128,
                          "owned_pages": 512, "thread_stack_bytes": 65536,
                          "free_pages_before_and_after": baseline,
                          "iso_sha256": hashlib.sha256(iso.read_bytes()).hexdigest()}))
    finally:
        suffix = "-no-rdrand" if args.no_rdrand else ""
        (ROOT / f"build/herdr-local-{args.cpus}cpu{suffix}.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
