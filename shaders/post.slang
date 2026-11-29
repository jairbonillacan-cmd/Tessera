// Devand Engine - Final HDR Composite: Underwater Wave Refraction + Bloom + CAS Sharpen + AgX Punchy Tonemap

[[vk::binding(0, 0)]] Sampler2D uHdrScene;
[[vk::binding(1, 0)]] Sampler2D uBloomTex;

struct PostPush {
    float4 params; // x = exposure, y = bloom strength, z = sharpen strength, w = underwaterFactor (0..1)
    float4 texel;  // xy = 1.0 / swapchainResolution, z = elapsed time (s) [freezes on pause!], w = unused
};
[[vk::push_constant]] PostPush pc;

struct VSOutput {
    float4 clipPos : SV_Position;
    float2 uv      : TEXCOORD0;
};

[shader("vertex")]
VSOutput vsFull(uint vertexId : SV_VertexID) {
    VSOutput outv;
    float2 pos = float2((vertexId == 2u) ? 3.0 : -1.0, (vertexId == 1u) ? 3.0 : -1.0);
    outv.clipPos = float4(pos, 0.0, 1.0);
    outv.uv = pos * 0.5 + 0.5;
    return outv;
}

// Authentic Troy Sobotka AgX Filmic Tone Mapping (clean hue preservation on blazing sun & amber!)
float3 agxDefaultContrastApprox(float3 x) {
    float3 x2 = x * x;
    float3 x4 = x2 * x2;
    return + 15.5     * x4 * x2
           - 40.14    * x4 * x
           + 31.96    * x4
           - 6.868    * x2 * x
           + 0.4298   * x2
           + 0.1191   * x
           - 0.00232;
}

float srgbToLinearChannel(float c) {
    float s = saturate(c);
    return (s <= 0.04045) ? (s / 12.92) : pow((s + 0.055) / 1.055, 2.4);
}

float3 agxPunchyTonemap(float3 val) {
    static const float3x3 agxMat = float3x3(
        0.842479062253094,  0.0784335999999992, 0.0792237451477643,
        0.0423282422610123, 0.878468636469772,  0.0791661274605434,
        0.0423756549057051, 0.0784336,          0.879142973793104
    );
    static const float3x3 agxMatInv = float3x3(
        1.19687900512017,   -0.0980208811401368, -0.0990297440797205,
       -0.0528968517574562,  1.15190312990417,   -0.0989611768448433,
       -0.0529716355144438, -0.0980434501171241,  1.15107367264116
    );

    const float minEv = -12.47393;
    const float maxEv = 4.026069;

    val = max(val, float3(1e-6, 1e-6, 1e-6));
    // Rows of agxMat/agxMatInv sum to 1.0 (column-vector transform -> mul(mat, val) in Slang!)
    val = mul(agxMat, val);
    val = clamp(log2(max(val, float3(1e-6, 1e-6, 1e-6))), minEv, maxEv);
    val = (val - minEv) / (maxEv - minEv);
    val = agxDefaultContrastApprox(val);
    val = mul(agxMatInv, val);
    val = saturate(val);

    // Authentic Troy Sobotka AgX Punchy CDL look: crisp velvet shadows, vibrant foliage & bark,
    // pure neutral whites, and smooth golden highlight rolloff with zero grey haze veil!
    val = pow(max(val, float3(0.0, 0.0, 0.0)), float3(1.24, 1.24, 1.26));
    float l = dot(val, float3(0.2126, 0.7152, 0.0722));
    val = lerp(float3(l, l, l), val, 1.24);
    return saturate(val);
}

[shader("fragment")]
float4 fsPost(VSOutput inp) : SV_Target0 {
    float2 uv = inp.uv;
    float2 tx = pc.texel.xy;
    float underwater = saturate(pc.params.w);
    float elapsed = pc.texel.z;

    // Gentle, silky underwater wave refraction distortion (damped smoothly at viewport borders,
    // driven exclusively by `elapsed` = `input.elapsed_secs` so pausing freezes motion 100%!)
    if (underwater > 0.001) {
        float2 edgeDist = min(uv, 1.0 - uv);
        float edgeMask = smoothstep(0.0, 0.08, min(edgeDist.x, edgeDist.y));
        float waveX = sin(uv.y * 19.0 + elapsed * 2.2) * 0.65
                    + cos(uv.y * 31.0 - elapsed * 1.6 + uv.x * 7.0) * 0.35;
        float waveY = cos(uv.x * 16.0 - elapsed * 1.9) * 0.65
                    + sin(uv.x * 27.0 + elapsed * 2.4 - uv.y * 6.0) * 0.35;
        float2 warp = float2(waveX, waveY) * (0.0032 * underwater * edgeMask);
        uv = clamp(uv + warp, tx * 1.5, 1.0 - tx * 1.5);
    }

    // Gentle Contrast Adaptive Sharpening (slightly softened underwater for authentic liquid optics)
    float3 c  = uHdrScene.Sample(uv).rgb;
    float3 n  = uHdrScene.Sample(uv + float2( 0.0, -tx.y)).rgb;
    float3 s  = uHdrScene.Sample(uv + float2( 0.0,  tx.y)).rgb;
    float3 w  = uHdrScene.Sample(uv + float2(-tx.x,  0.0)).rgb;
    float3 e  = uHdrScene.Sample(uv + float2( tx.x,  0.0)).rgb;

    float3 minRgb = min(c, min(min(n, s), min(w, e)));
    float3 maxRgb = max(c, max(max(n, s), max(w, e)));
    float sharpenAmt = pc.params.z * lerp(0.11, 0.04, underwater);
    float3 sharp = c + (c * 4.0 - (n + s + w + e)) * sharpenAmt;

    // Physically-based multi-mip Dual-Kawase HDR Bloom (cleanly skipped when bloom is disabled!)
    // Clean neighbor clamp (0.92..1.08) preserves crisp 32x32 pixel art with zero halos!
    float3 hdr = clamp(sharp, minRgb * 0.92, maxRgb * 1.08);
    if (pc.params.y > 0.0001) {
        hdr += uBloomTex.Sample(uv).rgb * pc.params.y;
    }

    // Subtle underwater cyan-turquoise optical absorption tint in HDR
    if (underwater > 0.001) {
        hdr *= lerp(float3(1.0, 1.0, 1.0), float3(0.72, 0.96, 1.08), underwater * 0.65);
    }

    // Exposure + Authentic AgX Punchy Filmic Tone Mapping (outputs display-referred sRGB!)
    float3 displaySrgb = agxPunchyTonemap(hdr * pc.params.x);

    // Subtle cinematic edge vignette (slightly deeper aqua-teal rim when submerged underwater!)
    float2 d = inp.uv * 2.0 - 1.0;
    float r2 = dot(d, d);
    float vig = 1.0 - r2 * lerp(0.11, 0.22, underwater);
    displaySrgb *= clamp(vig, 0.74, 1.0);
    if (underwater > 0.001) {
        float edgeRim = smoothstep(0.45, 1.45, r2) * underwater;
        displaySrgb = lerp(displaySrgb, displaySrgb * float3(0.60, 0.95, 1.05) + float3(0.01, 0.055, 0.075), edgeRim * 0.42);
    }

    // CRITICAL: Swapchain is VK_FORMAT_B8G8R8A8_SRGB (hardware encodes linear -> sRGB).
    // Apply exact piecewise IEC 61966-2-1 sRGB->linear EOTF so dark shadows match AgX exactly!
    float3 linearOut = float3(
        srgbToLinearChannel(displaySrgb.r),
        srgbToLinearChannel(displaySrgb.g),
        srgbToLinearChannel(displaySrgb.b)
    );
    return float4(linearOut, 1.0);
}
