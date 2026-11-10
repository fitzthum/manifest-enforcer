#!/usr/bin/env bash
#
# Build the manifest-enforcer extension image.
#
# Produces an EROFS + dm-verity disk image compatible with kata's
# composable guest extension mount path.
#
# Requires root privileges for loop devices and dm-verity formatting.
set -o errexit
set -o nounset
set -o pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root_dir="$(cd "${script_dir}/.." && pwd)"

ARCH="${ARCH:-$(uname -m)}"
TARGET="${TARGET:-${ARCH}-unknown-linux-gnu}"

BUILD_VARIANT="enforcer-extension"
IMAGE_NAME="kata-containers-${BUILD_VARIANT}.img"
ROOTFS_DIR="${ROOTFS_DIR:-${repo_root_dir}/build/enforcer-extension-rootfs}"
OUTPUT_DIR="${OUTPUT_DIR:-${repo_root_dir}/build/enforcer-extension-image}"

ROOTFS_START_MB=1
IMAGE_SIZE_ALIGNMENT_MB="${IMAGE_SIZE_ALIGNMENT_MB:-128}"

info() { echo "[build-extension] $*"; }
die() { echo "[build-extension] ERROR: $*" >&2; exit 1; }

# --- Phase 1: build binary (no root needed) ---

build_binary() {
	info "Building manifest-enforcer (TARGET=${TARGET})"
	cargo build --release --target "${TARGET}" --manifest-path "${repo_root_dir}/Cargo.toml"

	local bin="${repo_root_dir}/target/${TARGET}/release/manifest-enforcer"
	[[ -f "${bin}" ]] || die "binary not found at ${bin}"
	strip "${bin}"
	info "Binary size: $(du -h "${bin}" | cut -f1)"
}

assemble_rootfs() {
	info "Assembling extension rootfs at ${ROOTFS_DIR}"
	rm -rf "${ROOTFS_DIR}"
	mkdir -p "${ROOTFS_DIR}"

	install -D -m0755 \
		"${repo_root_dir}/target/${TARGET}/release/manifest-enforcer" \
		"${ROOTFS_DIR}/usr/local/bin/manifest-enforcer"

	install -D -m0644 \
		"${script_dir}/components.toml" \
		"${ROOTFS_DIR}/etc/kata-extensions/components.toml"

	info "Rootfs contents:"
	find "${ROOTFS_DIR}" -printf '  %P\n' | sort
}

# If re-invoked with sudo, skip the build phase
if [[ "${1:-}" != "--image-only" ]]; then
	build_binary
	assemble_rootfs

	if [[ "${EUID}" -ne 0 ]]; then
		command -v sudo >/dev/null 2>&1 || die "root privileges required for image creation"
		exec sudo bash "$0" --image-only
	fi
else
	shift
fi

# --- Phase 2: create image (root needed) ---

cleanup_paths=()
loop_device=""

cleanup() {
	if [[ -n "${loop_device}" ]]; then
		losetup -d "${loop_device}" >/dev/null 2>&1 || true
	fi
	for path in "${cleanup_paths[@]}"; do
		rm -rf "${path}"
	done
}
trap cleanup EXIT

for cmd in dd losetup mkfs.erofs parted stat truncate udevadm veritysetup; do
	command -v "${cmd}" >/dev/null 2>&1 || die "${cmd} is required"
done

[[ -d "${ROOTFS_DIR}" ]] || die "rootfs not found at ${ROOTFS_DIR}"

staging_dir="$(mktemp -d)"
cleanup_paths+=("${staging_dir}")

fs_image="$(mktemp)"
cleanup_paths+=("${fs_image}")

info "Creating EROFS payload"
cp -a "${ROOTFS_DIR}"/. "${staging_dir}/"
if [[ -d "${staging_dir}/etc" ]]; then
	touch "${staging_dir}/etc/machine-id"
fi
mkfs.erofs -zlz4hc -Enoinline_data "${fs_image}" "${staging_dir}"

fs_size_bytes="$(stat -c "%s" "${fs_image}")"
image_size_mb=$(( ((fs_size_bytes + 1048576) / 1048576) + 1 + ROOTFS_START_MB ))
image_size_mb=$(( (image_size_mb * 100 / 99) + 1 ))
remainder=$(( image_size_mb % IMAGE_SIZE_ALIGNMENT_MB ))
if [[ "${remainder}" != "0" ]]; then
	image_size_mb=$(( image_size_mb + IMAGE_SIZE_ALIGNMENT_MB - remainder ))
fi

mkdir -p "${OUTPUT_DIR}"
image="${OUTPUT_DIR}/${IMAGE_NAME}"
root_hash_file="${OUTPUT_DIR}/root_hash_${BUILD_VARIANT}.txt"

info "Creating raw disk image (${image_size_mb} MiB)"
rm -f "${image}"
truncate -s "${image_size_mb}M" "${image}"

hash_start_mb=$(( image_size_mb * 99 / 100 ))
[[ "${hash_start_mb}" -gt "${ROOTFS_START_MB}" ]] || die "image too small"

parted -s -a optimal "${image}" -- \
	mklabel msdos \
	mkpart primary ext4 "${ROOTFS_START_MB}MiB" "${hash_start_mb}MiB" \
	mkpart primary ext4 "${hash_start_mb}MiB" 100% \
	set 1 boot on

device="$(losetup -P -f --show "${image}")"
loop_device="${device}"
udevadm settle --timeout=30

for _ in $(seq 1 5); do
	[[ -b "${device}p1" ]] && break
	sleep 1
done
[[ -b "${device}p1" ]] || die "partition ${device}p1 was not created"

info "Writing EROFS payload to ${device}p1"
dd if="${fs_image}" of="${device}p1" bs=4M conv=fsync status=none

[[ -b "${device}p2" ]] || die "expected dm-verity hash partition ${device}p2"

info "Formatting dm-verity hash device"
verity_output="$(veritysetup format --no-superblock "${device}p1" "${device}p2" 2>&1)"

read_field() { printf '%s\n' "${verity_output}" | sed -n "s/^$1:[[:space:]]*//p" | sed 's/ \[.*//'; }

root_hash="$(read_field "Root hash")"
salt="$(read_field "Salt")"
data_blocks="$(read_field "Data blocks")"
data_block_size="$(read_field "Data block size")"
hash_block_size="$(read_field "Hash block size")"

printf 'root_hash=%s,salt=%s,data_blocks=%s,data_block_size=%s,hash_block_size=%s\n' \
	"${root_hash}" "${salt}" "${data_blocks}" "${data_block_size}" "${hash_block_size}" \
	> "${root_hash_file}"

info "Verity params:"
sed 's/^/  /' "${root_hash_file}"
info "Image built: ${image}"
