cbuffer grid_params : register(b4)
{
    float4 gu_right : packoffset(c0);
    float4 gu_up : packoffset(c1);
    float4 gu_forward : packoffset(c2);
    float4 gu_range : packoffset(c3);
};

cbuffer scene_fs : register(b1)
{
    row_major float4x4 sc_view_projection : packoffset(c0);
    row_major float4x4 sc_inv_view_projection : packoffset(c4);
    float4 sc_render_options : packoffset(c8);
    float4 sc_camera_position : packoffset(c9);
    float4 sc_env_params : packoffset(c10);
    float4 sc_projection_params : packoffset(c11);
    row_major float4x4 sc_view : packoffset(c12);
    float4 sc_selection_color : packoffset(c16);
};


static float gl_FragDepth;
static float2 v_ndc;
static float4 frag_color;
static float4 frag_ambient;

struct SPIRV_Cross_Input
{
    float2 v_ndc : TEXCOORD0;
};

struct SPIRV_Cross_Output
{
    float4 frag_color : SV_Target0;
    float4 frag_ambient : SV_Target1;
    float gl_FragDepth : SV_Depth;
};

float grid_coverage(float across)
{
    return clamp((max(gu_forward.w * 0.5f, 0.5f) + 0.5f) - across, 0.0f, 1.0f) * min(gu_forward.w, 1.0f);
}

float4 grid_lines(float at, float spacing, float footprint, float4 color)
{
    float param = (abs(frac((at / spacing) + 0.5f) - 0.5f) * spacing) / footprint;
    return float4(color.xyz, color.w * grid_coverage(param));
}

float4 grid_stronger(float4 a, float4 b)
{
    bool4 _116 = (b.w > a.w).xxxx;
    return float4(_116.x ? b.x : a.x, _116.y ? b.y : a.y, _116.z ? b.z : a.z, _116.w ? b.w : a.w);
}

float4 grid_ruling(float at, float footprint)
{
    float _157 = log2((footprint * 8.0f) * gu_range.y) * 0.3010300099849700927734375f;
    float _160 = frac(_157);
    float _166 = exp2((floor(_157) + 1.0f) * 3.3219280242919921875f);
    float param = at;
    float param_1 = _166;
    float param_2 = footprint;
    float4 param_3 = float4(0.4199999868869781494140625f, 0.4699999988079071044921875f, 0.5099999904632568359375f, 0.4000000059604644775390625f * (1.0f - _160));
    float4 lines = grid_lines(param, param_1, param_2, param_3);
    float param_4 = at;
    float param_5 = _166 * 10.0f;
    float param_6 = footprint;
    float4 param_7 = lerp(float4(0.4799999892711639404296875f, 0.550000011920928955078125f, 0.60000002384185791015625f, 0.64999997615814208984375f), float4(0.4199999868869781494140625f, 0.4699999988079071044921875f, 0.5099999904632568359375f, 0.4000000059604644775390625f), _160.xxxx);
    float4 param_8 = lines;
    float4 param_9 = grid_lines(param_4, param_5, param_6, param_7);
    lines = grid_stronger(param_8, param_9);
    float param_10 = at;
    float param_11 = _166 * 100.0f;
    float param_12 = footprint;
    float4 param_13 = float4(0.4799999892711639404296875f, 0.550000011920928955078125f, 0.60000002384185791015625f, 0.64999997615814208984375f);
    float4 param_14 = lines;
    float4 param_15 = grid_lines(param_10, param_11, param_12, param_13);
    return grid_stronger(param_14, param_15);
}

float grid_fade(float3 position)
{
    if (sc_projection_params.x > 0.5f)
    {
        return 1.0f;
    }
    return 1.0f - smoothstep(0.0f, gu_range.x, distance(position, sc_camera_position.xyz));
}

float grid_depth(float3 position)
{
    float4 _243 = mul(float4(position, 1.0f), sc_view_projection);
    return clamp(_243.z / _243.w, 0.0f, 1.0f);
}

float2 grid_axis(float3 origin, float3 ray, float3 axis)
{
    float _276 = dot(ray, axis);
    float _281 = 1.0f - (_276 * _276);
    if (_281 < 9.999999717180685365747194737196e-10f)
    {
        return 0.0f.xx;
    }
    float _292 = dot(ray, origin);
    float _296 = dot(axis, origin);
    if ((sc_projection_params.x < 0.5f) && ((((_276 * _296) - _292) / _281) <= 0.0f))
    {
        return 0.0f.xx;
    }
    float3 _323 = axis * ((_296 - (_276 * _292)) / _281);
    float4 _332 = mul(float4(_323, 1.0f), sc_view_projection);
    float _334 = _332.w;
    if (_334 <= 0.0f)
    {
        return 0.0f.xx;
    }
    float param = length((((_332.xy / _334.xx) - v_ndc) * 0.5f) * float2(gu_right.w, gu_up.w));
    float3 param_1 = _323;
    float3 param_2 = _323;
    return float2(grid_coverage(param) * grid_fade(param_1), grid_depth(param_2));
}

float3 srgb_to_linear(float3 c)
{
    return lerp(pow(max((c + 0.054999999701976776123046875f.xxx) * 0.947867333889007568359375f.xxx, 0.0f.xxx), 2.400000095367431640625f.xxx), c * 0.077399380505084991455078125f.xxx, step(c, 0.040449999272823333740234375f.xxx));
}

void frag_main()
{
    bool _377 = sc_projection_params.x > 0.5f;
    float3 _392 = (gu_right.xyz * v_ndc.x) + (gu_up.xyz * v_ndc.y);
    bool3 _400 = _377.xxx;
    float3 _402 = sc_camera_position.xyz + float3(_400.x ? _392.x : 0.0f.xxx.x, _400.y ? _392.y : 0.0f.xxx.y, _400.z ? _392.z : 0.0f.xxx.z);
    float3 _412 = normalize(gu_forward.xyz + float3(_400.x ? 0.0f.xxx.x : _392.x, _400.y ? 0.0f.xxx.y : _392.y, _400.z ? 0.0f.xxx.z : _392.z));
    float4 color = 0.0f.xxxx;
    float depth = 0.0f;
    float _418 = _412.y;
    float _420;
    if (_418 < 0.0f)
    {
        _420 = min(_418, -9.9999999747524270787835121154785e-07f);
    }
    else
    {
        _420 = max(_418, 9.9999999747524270787835121154785e-07f);
    }
    float _438 = (-_402.y) / _420;
    if (_377 || (_438 > 0.0f))
    {
        float3 _450 = _402 + (_412 * _438);
        float _453;
        if (_377)
        {
            _453 = 1.0f;
        }
        else
        {
            _453 = _438 / dot(_412, gu_forward.xyz);
        }
        float _478 = _453 * 2.0f;
        float3 _482 = (gu_right.xyz - (_412 * (gu_right.y / _420))) * (_478 / gu_right.w);
        float3 _499 = (gu_up.xyz - (_412 * (gu_up.y / _420))) * (_478 / gu_up.w);
        float param = _450.x;
        float param_1 = max(length(float2(_482.x, _499.x)), 9.999999717180685365747194737196e-10f);
        float param_2 = _450.z;
        float param_3 = max(length(float2(_482.z, _499.z)), 9.999999717180685365747194737196e-10f);
        float4 param_4 = grid_ruling(param, param_1);
        float4 param_5 = grid_ruling(param_2, param_3);
        color = grid_stronger(param_4, param_5);
        float _532;
        if (_377)
        {
            _532 = smoothstep(0.0199999995529651641845703125f, 0.1500000059604644775390625f, abs(_418));
        }
        else
        {
            float3 param_6 = _450;
            _532 = grid_fade(param_6);
        }
        float4 _677 = color;
        _677.w = _677.w * _532;
        color = _677;
        float3 param_7 = _450;
        depth = grid_depth(param_7);
    }
    float3 param_8 = _402;
    float3 param_9 = _412;
    float3 param_10 = float3(1.0f, 0.0f, 0.0f);
    float2 _560 = grid_axis(param_8, param_9, param_10);
    float3 param_11 = _402;
    float3 param_12 = _412;
    float3 param_13 = float3(0.0f, 0.0f, 1.0f);
    float2 _568 = grid_axis(param_11, param_12, param_13);
    float _575 = _560.x;
    float _585 = _568.x;
    float4 param_14 = float4(0.939999997615814208984375f, 0.23000000417232513427734375f, 0.2800000011920928955078125f, _575);
    float4 param_15 = float4(0.180000007152557373046875f, 0.5299999713897705078125f, 1.0f, _585);
    float4 _593 = grid_stronger(param_14, param_15);
    float _595 = _593.w;
    if (_595 > 0.0f)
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
        float _622 = _595 + (color.w * (1.0f - _595));
        color = float4(lerp(color.xyz, _593.xyz, (_595 / _622).xxx), _622);
    }
    if (color.w < 0.00200000009499490261077880859375f)
    {
        discard;
    }
    gl_FragDepth = depth;
    float3 param_16 = color.xyz;
    frag_color = float4(srgb_to_linear(param_16), color.w);
    frag_ambient = float4(0.0f, 0.0f, 0.0f, color.w);
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    v_ndc = stage_input.v_ndc;
    frag_main();
    SPIRV_Cross_Output stage_output;
    stage_output.gl_FragDepth = gl_FragDepth;
    stage_output.frag_color = frag_color;
    stage_output.frag_ambient = frag_ambient;
    return stage_output;
}
