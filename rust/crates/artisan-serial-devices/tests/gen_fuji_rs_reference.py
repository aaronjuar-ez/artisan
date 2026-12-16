#!/usr/bin/env python3
"""Generates tests/fixtures/fuji_rampsoak.json: the byte frames FujiPID.replaysetrs writes.

The FujiPID class is taken from src/artisanlib/pid_control.py with ast, so the methods that run
are the real ones (replaysetrs, setsegment, setrampsoak, message2send, dec2HexRaw, fujiCrc16).
Only the environment is stubbed:

* the serial layer (aw.ser.sendFUJIcommand) records the request and echoes it, which is the
  success reply of a write. The "silent" cases return no bytes instead, a controller that does
  not answer;
* QApplication.translate returns its text, and libtime.sleep does nothing;
* aw.qmc.adderror and aw.sendmessage record their messages.

Each case runs its commands in order on one FujiPID, because replaysetrs remembers the segment
values it last wrote (the changeflag logic). Python's message2send can send a CRC of one byte
(when the CRC's low byte is zero), and the Rust driver always sends two. Such a frame aborts the
run, so the fixture only holds frames the Rust builder matches.

Run from any directory:  python3 gen_fuji_rs_reference.py [path/to/pid_control.py]
"""

import ast
import json
import logging
import platform
import sys
import types
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_SOURCE = HERE.parents[3] / "src" / "artisanlib" / "pid_control.py"
OUTPUT = HERE / "fixtures" / "fuji_rampsoak.json"


# Messages that do not stop replaysetrs: a failed segment write or a failed ramp/soak switch-on
# only reports, and the rest of the command still runs.
NON_STOPPING = {
    "Segment values could not be written into PID",
    "RampSoak could not be changed",
}


class CrcQuirk(RuntimeError):
    """Python's message2send sent a frame the Rust builder does not reproduce."""


def load_fuji_class(source: Path):
    tree = ast.parse(source.read_text(encoding="utf-8"), filename=str(source))
    class_node = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == "FujiPID")
    module = ast.Module(body=[class_node], type_ignores=[])
    ast.fix_missing_locations(module)
    namespace = {
        "libtime": types.SimpleNamespace(sleep=lambda _seconds: None),
        "QApplication": types.SimpleNamespace(translate=lambda _context, text: text),
        "hex2int": lambda hi, lo: (hi << 8) | lo,
        "_log": logging.getLogger("fuji_rs_reference"),
    }
    exec(compile(module, str(source), "exec"), namespace)  # noqa: S102 - the source is the repo's own file
    return namespace["FujiPID"]


def install_spies(fuji_cls, crc_calls):
    """Wraps fujiCrc16 to record each (payload, crc) and message2send to check the frame it returns."""
    original_crc = fuji_cls.fujiCrc16

    def recording_crc(string):
        crc = original_crc(string)
        crc_calls.append((bytes(string), crc))
        return crc

    fuji_cls.fujiCrc16 = staticmethod(recording_crc)

    original_message2send = fuji_cls.message2send

    def checked_message2send(self, *args):
        del crc_calls[:]
        frame = original_message2send(self, *args)
        if len(crc_calls) != 1:
            raise RuntimeError(f"expected one CRC per frame, got {len(crc_calls)}")
        payload, crc = crc_calls[0]
        # The Rust builder appends the CRC low byte first, always two bytes.
        expected = payload + bytes([crc & 0xFF, crc >> 8])
        if frame != expected:
            raise CrcQuirk(f"CRC low byte is zero: python frame {frame.hex()}, rust frame {expected.hex()}")
        return frame

    fuji_cls.message2send = checked_message2send


MODELS = {
    # model name: (controlETpid type, station)
    "pxg4": 0,
    "pxr": 1,
    "pxf": 4,
}


def make_aw(model: str, station: int, silent: bool, frames: list, messages: list):
    type_code = MODELS[model]

    def send(binstring, _nbytes):
        frame = bytes(binstring)
        frames.append(frame.hex())
        return b"" if silent else frame

    ser = types.SimpleNamespace(
        controlETpid=[type_code, station],
        useModbusPort=False,
        sendFUJIcommand=send,
    )
    qmc = types.SimpleNamespace(adderror=lambda message, *_args: messages.append(message))
    return types.SimpleNamespace(ser=ser, qmc=qmc, sendmessage=lambda message: None)


def segments_text(rows):
    return "".join("SETRS::" + "::".join(str(x) for x in row) for row in rows)


def run_case(fuji_cls, crc_calls, case):
    frames: list = []
    messages: list = []
    aw = make_aw(case["model"], case["station"], case["silent"], frames, messages)
    fuji = fuji_cls(aw)
    results = []
    for command in case["commands"]:
        frames.clear()
        messages.clear()
        raised = None
        try:
            fuji.replaysetrs(command)
        except CrcQuirk:
            raise
        except Exception as exc:  # the Python behaviour being recorded
            raised = type(exc).__name__
        stopping = raised is not None or any(m not in NON_STOPPING for m in messages)
        status = "error" if stopping else "ok"
        results.append({
            "command": command,
            "status": status,
            "frames": list(frames),
            "messages": list(messages),
            "raised": raised,
        })
    return results


def cases():
    pxg4_defaults_seq = [
        "SETRS::270.0::3::0::SETRS::300.0::3::0::SETRS::350.0::3::0",
        "SETRS::270.0::3::0::SETRS::300.0::3::0::SETRS::350.0::3::0",
        "SETRS::275.5::3::0::SETRS::300.0::3::0::SETRS::350.0::3::0",
        "SETRS::275.5::3::0::SETRS::300.0::4::0::SETRS::350.0::3::0",
    ]
    fifteen = [(200 + i, i % 5, 0) for i in range(15)]
    sixteen = [(200 + i, i % 5, 0) for i in range(16)]
    seventeen = [(200 + i, i % 5, 0) for i in range(17)]
    return [
        # PXG4 (controlETpid type 0), station 1 unless noted
        {"name": "pxg4_single_segment", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::270.0::3::0"]},
        {"name": "pxg4_defaults_write_nothing_but_ramp_soak_on", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::270.0::180::0::SETRS::300.0::180::0"]},
        {"name": "pxg4_five_segments", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::270::1::0::SETRS::300::2::1::SETRS::350::3::0::SETRS::400::4::0::SETRS::450::5::2"]},
        {"name": "pxg4_remembered_values_between_commands", "model": "pxg4", "station": 1, "silent": False,
         "commands": pxg4_defaults_seq},
        {"name": "pxg4_trailing_separator", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::270.0::3::0::"]},
        {"name": "pxg4_spaces_and_plus_sign", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS:: 280.0 ::+3::0"]},
        {"name": "pxg4_four_segments_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::270.0::3::0::SETRS::300.0::3::0::SETRS::350.0::3::0::SETRS::400.0::3::0"]},
        {"name": "pxg4_fifteen_segments", "model": "pxg4", "station": 1, "silent": False,
         "commands": [segments_text(fifteen)]},
        {"name": "pxg4_sixteen_segments_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": [segments_text(sixteen)]},
        {"name": "pxg4_seventeen_segments_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": [segments_text(seventeen)]},
        {"name": "pxg4_two_field_row_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::300::3::SETRS::300::3::0::5"]},
        {"name": "pxg4_empty_command_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS"]},
        {"name": "pxg4_empty_middle_segment_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRSSETRS::300::3::0"]},
        {"name": "pxg4_non_integer_ramp_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::300::3.0::0"]},
        {"name": "pxg4_malformed_ramp_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::300::abc::0::SETRS::310::3::0"]},
        {"name": "pxg4_nan_sv_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::nan::3::0"]},
        {"name": "pxg4_infinite_sv_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::inf::3::0"]},
        {"name": "pxg4_segment_without_separator_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS300"]},
        {"name": "pxg4_short_segment_rejected", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::300"]},
        # A failing row stops the loop, but the rows before it are already written.
        {"name": "pxg4_error_after_earlier_segments_keeps_their_frames", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::280.0::3::0::SETRS::300.0::3::0::SETRS::310::3"]},
        {"name": "pxg4_bad_ramp_after_a_written_row", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::280.0::3::0::SETRS::300::abc::0"]},
        # The failed row already stored its SV, so the next command does not rewrite it.
        {"name": "pxg4_cache_after_failed_row", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::280.0::3::0::SETRS::300::abc::0", "SETRS::280.0::3::0::SETRS::300.0::3::0"]},
        {"name": "pxg4_text_before_first_setrs", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["300::3::0SETRS::310::3::0"]},
        {"name": "pxg4_zero_ramp", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::270.0::0::0"]},
        {"name": "pxg4_large_values_no_pad", "model": "pxg4", "station": 1, "silent": False,
         "commands": ["SETRS::1000.0::300::0"]},
        {"name": "pxg4_station_five", "model": "pxg4", "station": 5, "silent": False,
         "commands": ["SETRS::250::3::0"]},
        {"name": "pxg4_silent_controller", "model": "pxg4", "station": 1, "silent": True,
         "commands": ["SETRS::270.0::3::0::SETRS::300.0::3::0"]},
        # PXR (controlETpid type 1), station 2
        {"name": "pxr_three_segments", "model": "pxr", "station": 2, "silent": False,
         "commands": ["SETRS::120.0::4::1::SETRS::130.0::5::2::SETRS::140.0::6::0"]},
        {"name": "pxr_defaults_write_nothing", "model": "pxr", "station": 2, "silent": False,
         "commands": ["SETRS::100.0::3::0"]},
        {"name": "pxr_six_segments", "model": "pxr", "station": 2, "silent": False,
         "commands": [segments_text([(100 + i, 3, 0) for i in range(6)])]},
        {"name": "pxr_four_segments_rejected", "model": "pxr", "station": 2, "silent": False,
         "commands": [segments_text([(100 + i, 3, 0) for i in range(4)])]},
        {"name": "pxr_eight_segments_rejected", "model": "pxr", "station": 2, "silent": False,
         "commands": [segments_text([(100 + i, 3, 0) for i in range(8)])]},
        {"name": "pxr_nine_segments_rejected", "model": "pxr", "station": 2, "silent": False,
         "commands": [segments_text([(100 + i, 3, 0) for i in range(9)])]},
        # PXF (controlETpid type 4), station 3: replaysetrs rejects 3-field segments
        {"name": "pxf_three_field_rows_ignored", "model": "pxf", "station": 3, "silent": False,
         "commands": ["SETRS::300::3::0"]},
        {"name": "pxf_four_field_row_rejected", "model": "pxf", "station": 3, "silent": False,
         "commands": ["SETRS::300::3::0::5"]},
        {"name": "pxf_rows_ignored_and_ramp_soak_on", "model": "pxf", "station": 3, "silent": False,
         "commands": ["SETRS::300::3::0::SETRS::abc::x::y"]},
    ]


def main() -> int:
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_SOURCE
    fuji_cls = load_fuji_class(source)
    crc_calls: list = []
    install_spies(fuji_cls, crc_calls)
    out_cases = []
    for case in cases():
        results = run_case(fuji_cls, crc_calls, case)
        out_cases.append({**case, "commands": results})
    document = {
        "generator": "rust/crates/artisan-serial-devices/tests/gen_fuji_rs_reference.py",
        "source": str(source.relative_to(HERE.parents[3])) if source.is_relative_to(HERE.parents[3]) else source.name,
        "python": platform.python_version(),
        "cases": out_cases,
    }
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    total = sum(len(c["commands"]) for c in out_cases)
    frames = sum(len(r["frames"]) for c in out_cases for r in c["commands"])
    print(f"wrote {OUTPUT}: {len(out_cases)} cases, {total} commands, {frames} frames")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
