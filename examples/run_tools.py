"""Open the trusted, local MCP client demo. Python standard library only."""
import argparse
import subprocess
import tempfile
from common import HERE, executable, tools_config


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--exe")
    args = cli.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        run = subprocess.run([executable(args.exe), "--file", HERE / "tool-form.ndjson",
                              "--tools", tools_config(directory)])
        raise SystemExit(run.returncode)
