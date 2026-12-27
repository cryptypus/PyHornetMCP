"""Diagnostic script: inspect installed distributions via importlib.metadata."""
import importlib.metadata as md

dists = sorted(((d.metadata["Name"], d.version) for d in md.distributions() if d.metadata["Name"]), key=lambda x: x[0].lower())
for name, version in dists:
    print(f"{name}=={version}")
