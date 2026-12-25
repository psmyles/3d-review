#pragma clang diagnostic ignored "-Wmissing-prototypes"

#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

struct grid_params
{
    float4 right;
    float4 up;
    float4 forward;
    float4 range;
};

struct scene_fs
{
    float4x4 view_projection;
    float4x4 inv_view_projection;
    float4 render_options;
    float4 camera_position;
    float4 env_params;
    float4 projection_params;
    float4x4 view;
    float4 selection_color;
};

struct main0_out
{
    float4 frag_color [[color(0)]];
    float4 frag_ambient [[color(1)]];
    float gl_FragDepth [[depth(any)]];
};

struct main0_in
{
    float2 v_ndc [[user(locn0)]];
};

static inline __attribute__((always_inline))
float grid_coverage(thread const float& across, constant grid_params& gu)
{
    return fast::clamp((fast::max(gu.forward.w * 0.5, 0.5) + 0.5) - across, 0.0, 1.0) * fast::min(gu.forward.w, 1.0);
}

static inline __attribute__((always_inline))
float4 grid_lines(thread const float& at, thread const float& spacing, thread const float& footprint, thread const float4& color, constant grid_params& gu)
{
    float param = (abs(fract((at / spacing) + 0.5) - 0.5) * spacing) / footprint;
    return float4(color.xyz, color.w * grid_coverage(param, gu));
}

static inline __attribute__((always_inline))
float4 grid_stronger(thread const float4& a, thread const float4& b)
{
    return select(a, b, bool4(b.w > a.w));
}

static inline __attribute__((always_inline))
float4 grid_ruling(thread const float& at, thread const float& footprint, constant grid_params& gu)
{
    float _157 = log2((footprint * 8.0) * gu.range.y) * 0.3010300099849700927734375;
    float _160 = fract(_157);
    float _166 = exp2((floor(_157) + 1.0) * 3.3219280242919921875);
    float param = at;
    float param_1 = _166;
    float param_2 = footprint;
    float4 param_3 = float4(0.4199999868869781494140625, 0.4699999988079071044921875, 0.5099999904632568359375, 0.4000000059604644775390625 * (1.0 - _160));
    float4 lines = grid_lines(param, param_1, param_2, param_3, gu);
    float param_4 = at;
    float param_5 = _166 * 10.0;
    float param_6 = footprint;
    float4 param_7 = mix(float4(0.4799999892711639404296875, 0.550000011920928955078125, 0.60000002384185791015625, 0.64999997615814208984375), float4(0.4199999868869781494140625, 0.4699999988079071044921875, 0.5099999904632568359375, 0.4000000059604644775390625), float4(_160));
    float4 param_8 = lines;
    float4 param_9 = grid_lines(param_4, param_5, param_6, param_7, gu);
    lines = grid_stronger(param_8, param_9);
    float param_10 = at;
    float param_11 = _166 * 100.0;
    float param_12 = footprint;
    float4 param_13 = float4(0.4799999892711639404296875, 0.550000011920928955078125, 0.60000002384185791015625, 0.64999997615814208984375);
    float4 param_14 = lines;
    float4 param_15 = grid_lines(param_10, param_11, param_12, param_13, gu);
    return grid_stronger(param_14, param_15);
}

static inline __attribute__((always_inline))
float grid_fade(thread const float3& position, constant grid_params& gu, constant scene_fs& sc)
{
    if (sc.projection_params.x > 0.5)
    {
        return 1.0;
    }
    return 1.0 - smoothstep(0.0, gu.range.x, distance(position, sc.camera_position.xyz));
}

static inline __attribute__((always_inline))
float grid_depth(thread const float3& position, constant scene_fs& sc)
{
    float4 _243 = sc.view_projection * float4(position, 1.0);
    return fast::clamp(_243.z / _243.w, 0.0, 1.0);
}

static inline __attribute__((always_inline))
float2 grid_axis(thread const float3& origin, thread const float3& ray, thread const float3& axis, constant grid_params& gu, constant scene_fs& sc, thread float2& v_ndc)
{
    float _276 = dot(ray, axis);
    float _281 = 1.0 - (_276 * _276);
    if (_281 < 9.999999717180685365747194737196e-10)
    {
        return float2(0.0);
    }
    float _292 = dot(ray, origin);
    float _296 = dot(axis, origin);
    if ((sc.projection_params.x < 0.5) && ((((_276 * _296) - _292) / _281) <= 0.0))
    {
        return float2(0.0);
    }
    float3 _323 = axis * ((_296 - (_276 * _292)) / _281);
    float4 _332 = sc.view_projection * float4(_323, 1.0);
    float _334 = _332.w;
    if (_334 <= 0.0)
    {
        return float2(0.0);
    }
    float param = length((((_332.xy / float2(_334)) - v_ndc) * 0.5) * float2(gu.right.w, gu.up.w));
    float3 param_1 = _323;
    float3 param_2 = _323;
    return float2(grid_coverage(param, gu) * grid_fade(param_1, gu, sc), grid_depth(param_2, sc));
}

static inline __attribute__((always_inline))
float3 srgb_to_linear(thread const float3& c)
{
    return mix(powr(fast::max((c + float3(0.054999999701976776123046875)) * float3(0.947867333889007568359375), float3(0.0)), float3(2.400000095367431640625)), c * float3(0.077399380505084991455078125), step(c, float3(0.040449999272823333740234375)));
}

fragment main0_out main0(main0_in in [[stage_in]], constant scene_fs& sc [[buffer(1)]], constant grid_params& gu [[buffer(4)]])
{
    main0_out out = {};
    bool _377 = sc.projection_params.x > 0.5;
    float3 _392 = (gu.right.xyz * in.v_ndc.x) + (gu.up.xyz * in.v_ndc.y);
    bool3 _400 = bool3(_377);
    float3 _402 = sc.camera_position.xyz + select(float3(0.0), _392, _400);
    float3 _412 = fast::normalize(gu.forward.xyz + select(_392, float3(0.0), _400));
    float4 color = float4(0.0);
    float depth = 0.0;
    float _418 = _412.y;
    float _420;
    if (_418 < 0.0)
    {
        _420 = fast::min(_418, -9.9999999747524270787835121154785e-07);
    }
    else
    {
        _420 = fast::max(_418, 9.9999999747524270787835121154785e-07);
    }
    float _438 = (-_402.y) / _420;
    if (_377 || (_438 > 0.0))
    {
        float3 _450 = _402 + (_412 * _438);
        float _453;
        if (_377)
        {
            _453 = 1.0;
        }
        else
        {
            _453 = _438 / dot(_412, gu.forward.xyz);
        }
        float _478 = _453 * 2.0;
        float3 _482 = (gu.right.xyz - (_412 * (gu.right.y / _420))) * (_478 / gu.right.w);
        float3 _499 = (gu.up.xyz - (_412 * (gu.up.y / _420))) * (_478 / gu.up.w);
        float param = _450.x;
        float param_1 = fast::max(length(float2(_482.x, _499.x)), 9.999999717180685365747194737196e-10);
        float param_2 = _450.z;
        float param_3 = fast::max(length(float2(_482.z, _499.z)), 9.999999717180685365747194737196e-10);
        float4 param_4 = grid_ruling(param, param_1, gu);
        float4 param_5 = grid_ruling(param_2, param_3, gu);
        color = grid_stronger(param_4, param_5);
        float _532;
        if (_377)
        {
            _532 = smoothstep(0.0199999995529651641845703125, 0.1500000059604644775390625, abs(_418));
        }
        else
        {
            float3 param_6 = _450;
            _532 = grid_fade(param_6, gu, sc);
        }
        float4 _677 = color;
        _677.w = _677.w * _532;
        color = _677;
        float3 param_7 = _450;
        depth = grid_depth(param_7, sc);
    }
    float3 param_8 = _402;
    float3 param_9 = _412;
    float3 param_10 = float3(1.0, 0.0, 0.0);
    float2 _560 = grid_axis(param_8, param_9, param_10, gu, sc, in.v_ndc);
    float3 param_11 = _402;
    float3 param_12 = _412;
    float3 param_13 = float3(0.0, 0.0, 1.0);
    float2 _568 = grid_axis(param_11, param_12, param_13, gu, sc, in.v_ndc);
    float _575 = _560.x;
    float _585 = _568.x;
    float4 param_14 = float4(0.939999997615814208984375, 0.23000000417232513427734375, 0.2800000011920928955078125, _575);
    float4 param_15 = float4(0.180000007152557373046875, 0.5299999713897705078125, 1.0, _585);
    float4 _593 = grid_stronger(param_14, param_15);
    float _595 = _593.w;
    if (_595 > 0.0)
    {
        float _604;
        if (_585 > _575)
        {
            _604 = _568.y;
        }
        else
        {
            _604 = _560.y;
        }
        depth = _604;
        float _622 = _595 + (color.w * (1.0 - _595));
        color = float4(mix(color.xyz, _593.xyz, float3(_595 / _622)), _622);
    }
    if (color.w < 0.00200000009499490261077880859375)
    {
        discard_fragment();
    }
    out.gl_FragDepth = depth;
    float3 param_16 = color.xyz;
    out.frag_color = float4(srgb_to_linear(param_16), color.w);
    out.frag_ambient = float4(0.0, 0.0, 0.0, color.w);
    return out;
}

