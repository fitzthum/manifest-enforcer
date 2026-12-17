# Manifest Enforcer

This is a prototype of the manifest enforcer for Confidential Containers.

The goal of this component is to ensure that the workload that runs inside a podvm
matches the configuration specified in the Init-Data, particularly the pod spec JSON.

This is a prototype. Most of what is provided should be sound, but there are some
hacks, such as how we handle interactions with the Kata Agent.

See the [architecture](ARCHITECTURE.md) page for a few more details.
There is further information in comments in the source and in the commit messages.
