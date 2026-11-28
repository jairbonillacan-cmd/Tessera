// Devand Engine - Final HDR Composite: Physically-Based Bloom + CAS Sharpen + AgX Punchy Tonemap + Grading

[[vk::binding(0, 0)]] Sampler2D uHdrScene;
[[vk::binding(1, 0)]] Sampler2D uBloomTex;

struct PostPush {
    float4 params; // x = exposure, y = bloom strength, z = sharpen strength, w = unused
    float4 texel;  // xy = 1.0 / swapchainResolution, zw = unused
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

float3 agxPunchyTonemap(float3 val) {
    // AgX inset matrix (column-major)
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
    val = mul(val, agxMat);
    val = clamp(log2(max(val, float3(1e-6, 1e-6, 1e-6))), minEv, maxEv);
    val = (val - minEv) / (maxEv - minEv);
    val = agxDefaultContrastApprox(val);
    val = mul(val, agxMatInv);
    val = saturate(val);

    // Subtle AgX Punchy look (rich saturation + crisp dark woodland shadow contrast)
    float l = dot(val, float3(0.2126, 0.7152, 0.0722));
    val = pow(max(val, float3(0.0, 0.0, 0.0)), float3(1.16, 1.16, 1.16));
    val = lerp(float3(l, l, l), val, 1.18);
    return saturate(val);
}

[shader("fragment")]
float4 fsPost(VSOutput inp) : SV_Target0 {
    float2 uv = inp.uv;
    float2 tx = pc.texel.xy;

    // Gentle Contrast Adaptive Sharpening (keeps 16x16 pixel-art crisp after 4x MSAA!)
    float3 c  = uHdrScene.Sample(uv).rgb;
    float3 n  = uHdrScene.Sample(uv + float2( 0.0, -tx.y)).rgb;
    float3 s  = uHdrScene.Sample(uv + float2( 0.0,  tx.y)).rgb;
    float3 w  = uHdrScene.Sample(uv + float2(-tx.x,  0.0)).rgb;
    float3 e  = uHdrScene.Sample(uv + float2( tx.x,  0.0)).rgb;

    float3 minRgb = min(c, min(min(n, s), min(w, e)));
    float3 maxRgb = max(c, max(max(n, s), max(w, e)));
    float3 sharp = c + (c * 4.0 - (n + s + w + e)) * (pc.params.z * 0.14);
    // Add physically-based multi-mip Dual-Kawase HDR Bloom!
    float3 bloom = uBloomTex.Sample(uv).rgb;
    float3 hdr = clamp(sharp, minRgb * 0.85, maxRgb * 1.15) + bloom * pc.params.y;

    // Exposure + Authentic AgX Punchy Filmic Tone Mapping (outputs display-referred sRGB!)
    float3 displaySrgb = agxPunchyTonemap(hdr * pc.params.x);

    // Ultra-subtle cinematic edge vignette in display space
    float2 d = uv * 2.0 - 1.0;
    float vig = 1.0 - dot(d, d) * 0.11;
    displaySrgb *= clamp(vig, 0.82, 1.0);

    // CRITICAL: Swapchain is VK_FORMAT_B8G8R8A8_SRGB (hardware encodes linear -> sRGB).
    // Convert AgX display-sRGB back to linear so hardware sRGB produces authentic deep AgX contrast!
    float3 linearOut = pow(max(displaySrgb, float3(0.0, 0.0, 0.0)), float3(2.2, 2.2, 2.2));
    return float4(linearOut, 1.0);
}
