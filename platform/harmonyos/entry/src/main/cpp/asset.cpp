#include <asset/asset_api.h>
#include <cstring>

namespace {
constexpr char ALIAS[] = "oh-hatoba/device-kek/v1";
constexpr char DIAGNOSTIC_ALIAS[] = "oh-hatoba/diagnostics/device-kek/v1";
constexpr char BIOMETRIC_ALIAS[] = "oh-hatoba/biometric-vault/v1";
Asset_Attr Blob(Asset_Tag tag, const void *data, uint32_t size)
{
    Asset_Attr attr{};
    attr.tag = tag;
    attr.value.blob = {size, reinterpret_cast<uint8_t *>(const_cast<void *>(data))};
    return attr;
}

Asset_Attr Number(Asset_Tag tag, uint32_t value)
{
    Asset_Attr attr{};
    attr.tag = tag;
    attr.value.u32 = value;
    return attr;
}
int32_t Query(uint8_t *out, Asset_Attr alias)
{
    Asset_Attr query[] = {alias, Number(ASSET_TAG_RETURN_TYPE, ASSET_RETURN_ALL)};
    Asset_ResultSet results{};
    int32_t status = OH_Asset_Query(query, 2, &results);
    if (status == ASSET_SUCCESS) {
        status = ASSET_DATA_CORRUPTED;
        if (results.count == 1) {
            Asset_Attr *secret = OH_Asset_ParseAttr(&results.results[0], ASSET_TAG_SECRET);
            if (secret != nullptr && secret->value.blob.size == 32 && secret->value.blob.data != nullptr) {
                std::memcpy(out, secret->value.blob.data, 32);
                volatile uint8_t *data = secret->value.blob.data;
                for (uint32_t i = 0; i < 32; ++i) data[i] = 0;
                status = ASSET_SUCCESS;
            }
        }
    }
    OH_Asset_FreeResultSet(&results);
    return status;
}
}

// The candidate comes from Rust's OS CSPRNG. Existing assets are never replaced on errors.
extern "C" int32_t hatoba_device_key(uint8_t *out, const uint8_t *candidate, uint32_t diagnostic)
{
    if (out == nullptr || diagnostic > 1) return ASSET_INVALID_ARGUMENT;
    auto alias = diagnostic ? Blob(ASSET_TAG_ALIAS, DIAGNOSTIC_ALIAS, sizeof(DIAGNOSTIC_ALIAS) - 1)
                            : Blob(ASSET_TAG_ALIAS, ALIAS, sizeof(ALIAS) - 1);
    int32_t status = Query(out, alias);
    if (status != ASSET_NOT_FOUND || candidate == nullptr) return status;
    Asset_Attr attributes[] = {
        alias,
        Blob(ASSET_TAG_SECRET, candidate, 32),
        Number(ASSET_TAG_ACCESSIBILITY, ASSET_ACCESSIBILITY_DEVICE_FIRST_UNLOCKED),
        Number(ASSET_TAG_SYNC_TYPE, ASSET_SYNC_TYPE_NEVER),
        Number(ASSET_TAG_CONFLICT_RESOLUTION, ASSET_CONFLICT_THROW_ERROR),
    };
    status = OH_Asset_Add(attributes, 5);
    if (status != ASSET_SUCCESS && status != ASSET_DUPLICATED) return status;
    return Query(out, alias);
}

// Retire the old biometric Asset on explicit disable or after a verified HUKS rebind.
// No code path reads the old vault key or creates new authentication-bound Assets.
extern "C" int32_t hatoba_biometric_remove()
{
    Asset_Attr query = Blob(ASSET_TAG_ALIAS, BIOMETRIC_ALIAS, sizeof(BIOMETRIC_ALIAS) - 1);
    int32_t status = OH_Asset_Remove(&query, 1);
    return status == ASSET_NOT_FOUND ? ASSET_SUCCESS : status;
}
