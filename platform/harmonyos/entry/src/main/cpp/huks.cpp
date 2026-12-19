// The wrapping key never leaves HUKS. Rust owns the active slot, verifies a
// candidate before committing it, and aborts any abandoned decryption session.
#include <huks/native_huks_api.h>
#include <huks/native_huks_param.h>
#include <cstring>
#include <initializer_list>
#include <iterator>

namespace {
constexpr const char *ALIASES[] = {
    "oh-hatoba.biometric.v2.a", "oh-hatoba.biometric.v2.b",
};
constexpr char AAD[] = "oh-hatoba/biometric-vault/v2";
constexpr uint32_t KEY_LEN = 32;
constexpr uint32_t TAG_LEN = 16;
constexpr uint32_t CIPHER_LEN = KEY_LEN + TAG_LEN;
constexpr uint32_t NONCE_LEN = 12;
constexpr uint32_t BIOMETRICS = OH_HUKS_USER_AUTH_TYPE_FINGERPRINT | OH_HUKS_USER_AUTH_TYPE_FACE;
static_assert(TOKEN_CHALLENGE_LEN == 32);

OH_Huks_Blob Blob(const void *data, uint32_t length)
{
    return {length, static_cast<uint8_t *>(const_cast<void *>(data))};
}

OH_Huks_Blob Alias(uint32_t slot)
{
    return Blob(ALIASES[slot], static_cast<uint32_t>(std::strlen(ALIASES[slot])));
}

OH_Huks_Param Number(uint32_t tag, uint32_t value)
{
    OH_Huks_Param p{};
    p.tag = tag;
    p.uint32Param = value;
    return p;
}

OH_Huks_Param Bytes(uint32_t tag, const void *data, uint32_t length)
{
    OH_Huks_Param p{};
    p.tag = tag;
    p.blob = Blob(data, length);
    return p;
}

OH_Huks_Param Storage()
{
    return Number(OH_HUKS_TAG_AUTH_STORAGE_LEVEL, OH_HUKS_AUTH_STORAGE_LEVEL_ECE);
}

void Wipe(volatile uint8_t *data, uint32_t size)
{
    for (uint32_t i = 0; i < size; ++i) data[i] = 0;
}

struct Params {
    OH_Huks_ParamSet *set = nullptr;

    explicit Params(std::initializer_list<OH_Huks_Param> values)
    {
        if (OH_Huks_InitParamSet(&set).errorCode != OH_HUKS_SUCCESS ||
            OH_Huks_AddParams(set, values.begin(), values.size()).errorCode != OH_HUKS_SUCCESS ||
            OH_Huks_BuildParamSet(&set).errorCode != OH_HUKS_SUCCESS) {
            if (set) OH_Huks_FreeParamSet(&set);
            set = nullptr;
        }
    }

    Params(const Params &) = delete;
    Params &operator=(const Params &) = delete;

    ~Params()
    {
        if (!set) return;
        // BuildParamSet makes an owned copy of blob parameters.
        for (uint32_t i = 0; i < set->paramsCnt; ++i) {
            const auto &param = set->params[i];
            if (param.tag == OH_HUKS_TAG_AUTH_TOKEN) Wipe(param.blob.data, param.blob.size);
        }
        OH_Huks_FreeParamSet(&set);
    }
};

int32_t KeyStatus(int32_t code)
{
    if (code == OH_HUKS_SUCCESS) return 0;
    if (code == OH_HUKS_ERR_CODE_ITEM_NOT_EXIST || code == OH_HUKS_ERR_CODE_KEY_AUTH_PERMANENTLY_INVALIDATED)
        return 1;
    return -1;
}

bool Generate(const OH_Huks_Blob &alias, uint32_t mask)
{
    OH_Huks_Param noOverwrite{};
    noOverwrite.tag = OH_HUKS_TAG_KEY_OVERRIDE; // API 20, the minimum supported by this host.
    noOverwrite.boolParam = false;
    Params params{
        Storage(), noOverwrite,
        Number(OH_HUKS_TAG_ALGORITHM, OH_HUKS_ALG_AES),
        Number(OH_HUKS_TAG_PURPOSE, OH_HUKS_KEY_PURPOSE_ENCRYPT | OH_HUKS_KEY_PURPOSE_DECRYPT),
        Number(OH_HUKS_TAG_KEY_SIZE, OH_HUKS_AES_KEY_SIZE_256),
        Number(OH_HUKS_TAG_PADDING, OH_HUKS_PADDING_NONE),
        Number(OH_HUKS_TAG_BLOCK_MODE, OH_HUKS_MODE_GCM),
        Number(OH_HUKS_TAG_USER_AUTH_MODE, OH_HUKS_USER_AUTH_MODE_LOCAL),
        Number(OH_HUKS_TAG_USER_AUTH_TYPE, mask),
        Number(OH_HUKS_TAG_KEY_AUTH_ACCESS_TYPE, OH_HUKS_AUTH_ACCESS_INVALID_NEW_BIO_ENROLL),
        Number(OH_HUKS_TAG_CHALLENGE_TYPE, OH_HUKS_CHALLENGE_TYPE_NORMAL),
        Number(OH_HUKS_TAG_KEY_AUTH_PURPOSE, OH_HUKS_KEY_PURPOSE_DECRYPT),
    };
    return params.set && OH_Huks_GenerateKeyItem(&alias, params.set, nullptr).errorCode == OH_HUKS_SUCCESS;
}
} // namespace

extern "C" int32_t hatoba_huks_exists(uint32_t slot)
{
    if (slot >= std::size(ALIASES)) return -1;
    const auto alias = Alias(slot);
    Params params{Storage()};
    if (!params.set) return -1;
    return KeyStatus(OH_Huks_IsKeyItemExist(&alias, params.set).errorCode);
}

extern "C" int32_t hatoba_huks_delete(uint32_t slot)
{
    if (slot >= std::size(ALIASES)) return -1;
    const auto alias = Alias(slot);
    Params params{Storage()};
    if (!params.set) return -1;
    const auto code = OH_Huks_DeleteKeyItem(&alias, params.set).errorCode;
    return code == OH_HUKS_SUCCESS || code == OH_HUKS_ERR_CODE_ITEM_NOT_EXIST ? 0 : -1;
}

extern "C" void hatoba_huks_abort(uint64_t handle)
{
    auto session = Blob(&handle, sizeof(handle));
    Params params{Storage()};
    if (params.set) OH_Huks_AbortSession(&session, params.set);
}

extern "C" int32_t hatoba_huks_seal(uint32_t slot, uint32_t mask, const uint8_t *key,
    uint8_t *nonce, uint8_t *cipher)
{
    if (slot >= std::size(ALIASES) || !mask || (mask & ~BIOMETRICS) || !key || !nonce || !cipher) return -1;
    const auto alias = Alias(slot);
    if (!Generate(alias, mask)) return -1;

    // For a GCM key with KEY_AUTH_PURPOSE, HUKS generates the nonce itself.
    // Its one-shot output is ciphertext || authentication tag || nonce.
    Params params{
        Storage(),
        Number(OH_HUKS_TAG_ALGORITHM, OH_HUKS_ALG_AES),
        Number(OH_HUKS_TAG_PURPOSE, OH_HUKS_KEY_PURPOSE_ENCRYPT),
        Number(OH_HUKS_TAG_KEY_SIZE, OH_HUKS_AES_KEY_SIZE_256),
        Number(OH_HUKS_TAG_PADDING, OH_HUKS_PADDING_NONE),
        Number(OH_HUKS_TAG_BLOCK_MODE, OH_HUKS_MODE_GCM),
        Bytes(OH_HUKS_TAG_ASSOCIATED_DATA, AAD, sizeof(AAD) - 1),
    };
    uint64_t handle = 0;
    auto session = Blob(&handle, sizeof(handle));
    if (!params.set || OH_Huks_InitSession(&alias, params.set, &session, nullptr).errorCode != OH_HUKS_SUCCESS)
        return -1;
    uint8_t sealed[CIPHER_LEN + NONCE_LEN]{};
    auto input = Blob(key, KEY_LEN);
    auto output = Blob(sealed, sizeof(sealed));
    if (session.size != sizeof(handle) ||
        OH_Huks_FinishSession(&session, params.set, &input, &output).errorCode != OH_HUKS_SUCCESS ||
        output.size != sizeof(sealed)) {
        hatoba_huks_abort(handle);
        return -1;
    }
    std::memcpy(cipher, sealed, CIPHER_LEN);
    std::memcpy(nonce, sealed + CIPHER_LEN, NONCE_LEN);
    return 0;
}

extern "C" int32_t hatoba_huks_begin(uint32_t slot, const uint8_t *nonce, const uint8_t *cipher,
    uint64_t *handle, uint8_t *challenge)
{
    if (slot >= std::size(ALIASES) || !nonce || !cipher || !handle || !challenge) return -1;
    const auto alias = Alias(slot);
    Params params{
        Storage(),
        Number(OH_HUKS_TAG_ALGORITHM, OH_HUKS_ALG_AES),
        Number(OH_HUKS_TAG_PURPOSE, OH_HUKS_KEY_PURPOSE_DECRYPT),
        Number(OH_HUKS_TAG_KEY_SIZE, OH_HUKS_AES_KEY_SIZE_256),
        Number(OH_HUKS_TAG_PADDING, OH_HUKS_PADDING_NONE),
        Number(OH_HUKS_TAG_BLOCK_MODE, OH_HUKS_MODE_GCM),
        Bytes(OH_HUKS_TAG_ASSOCIATED_DATA, AAD, sizeof(AAD) - 1),
        Bytes(OH_HUKS_TAG_NONCE, nonce, NONCE_LEN),
        Bytes(OH_HUKS_TAG_AE_TAG, cipher + KEY_LEN, TAG_LEN),
    };
    if (!params.set) return -1;
    auto session = Blob(handle, sizeof(*handle));
    auto request = Blob(challenge, TOKEN_CHALLENGE_LEN);
    const auto code = OH_Huks_InitSession(&alias, params.set, &session, &request).errorCode;
    if (code != OH_HUKS_SUCCESS) return KeyStatus(code);
    if (session.size != sizeof(*handle) || request.size != TOKEN_CHALLENGE_LEN) {
        hatoba_huks_abort(*handle);
        return -1;
    }
    return 0;
}

// Consumes the session on every path. A lost session handle is a transient
// failure, unlike a missing key alias when starting decryption.
extern "C" int32_t hatoba_huks_open(uint64_t handle, const uint8_t *cipher,
    const uint8_t *token, uint32_t length, uint8_t *key)
{
    if (!cipher || !token || !length || length > 1024 || !key) {
        hatoba_huks_abort(handle);
        return -1;
    }
    Params params{Storage(), Bytes(OH_HUKS_TAG_AUTH_TOKEN, token, length)};
    if (!params.set) {
        hatoba_huks_abort(handle);
        return -1;
    }
    auto session = Blob(&handle, sizeof(handle));
    auto input = Blob(cipher, KEY_LEN);
    uint8_t plaintext[KEY_LEN]{};
    auto output = Blob(plaintext, sizeof(plaintext));
    const auto code = OH_Huks_FinishSession(&session, params.set, &input, &output).errorCode;
    const bool valid = code == OH_HUKS_SUCCESS && output.size == KEY_LEN;
    if (valid) std::memcpy(key, plaintext, KEY_LEN);
    Wipe(plaintext, sizeof(plaintext));
    if (valid) return 0;
    hatoba_huks_abort(handle);
    return code == OH_HUKS_ERR_CODE_KEY_AUTH_PERMANENTLY_INVALIDATED ? 1 : -1;
}
