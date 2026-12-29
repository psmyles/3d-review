struct PaletteEntry
{
    float4 r0;
    float4 r1;
    float4 r2;
};

struct DeformLane
{
    uint influence_first;
    uint influence_count;
    uint morph_first;
    uint morph_count;
};

struct MorphEntry
{
    uint shape;
    float px;
    float py;
    float pz;
    float nx;
    float ny;
    float nz;
};

struct MorphWeight
{
    float value;
};

struct InfluenceEntry
{
    uint entry;
    float weight;
};

struct LineVertex
{
    float px;
    float py;
    float pz;
    uint normal;
    float u;
    float v;
    uint tangent;
    uint color;
};

static const float2 _464[6] = { float2(0.0f, -1.0f), float2(1.0f, -1.0f), 1.0f.xx, float2(0.0f, -1.0f), 1.0f.xx, float2(0.0f, 1.0f) };

ByteAddressBuffer _91 : register(t5);
ByteAddressBuffer _186 : register(t2);
ByteAddressBuffer _218 : register(t3);
ByteAddressBuffer _281 : register(t0);
ByteAddressBuffer _298 : register(t1);
ByteAddressBuffer _380 : register(t4);
cbuffer scene_vs : register(b0)
{
    row_major float4x4 su_view_projection : packoffset(c0);
    row_major float4x4 su_inv_view_projection : packoffset(c4);
    float4 su_render_options : packoffset(c8);
    float4 su_camera_position : packoffset(c9);
    float4 su_env_params : packoffset(c10);
    float4 su_projection_params : packoffset(c11);
    row_major float4x4 su_view : packoffset(c12);
    float4 su_selection_color : packoffset(c16);
};

cbuffer line_params : register(b3)
{
    float4 lu_params : packoffset(c0);
    float4 lu_dense : packoffset(c1);
};


static float4 gl_Position;
static int gl_VertexIndex;
static float4 v_line;
static float4 v_color;

struct SPIRV_Cross_Input
{
    uint gl_VertexIndex : SV_VertexID;
};

struct SPIRV_Cross_Output
{
    noperspective float4 v_line : TEXCOORD0;
    float4 v_color : TEXCOORD1;
    float4 gl_Position : SV_Position;
};

uint4 deform_lane(uint vertex)
{
    DeformLane _96;
    _96.influence_first = _91.Load(vertex * 16 + 0);
    _96.influence_count = _91.Load(vertex * 16 + 4);
    _96.morph_first = _91.Load(vertex * 16 + 8);
    _96.morph_count = _91.Load(vertex * 16 + 12);
    return uint4(_96.influence_first, _96.influence_count, _96.morph_first, _96.morph_count);
}

float3 palette_point(PaletteEntry m, float3 p)
{
    float4 _125 = float4(p, 1.0f);
    return float3(dot(m.r0, _125), dot(m.r1, _125), dot(m.r2, _125));
}

float3 palette_direction(PaletteEntry m, float3 v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

void apply_deform(uint4 lane, inout float3 position, inout float3 normal, inout float3 tangent)
{
    bool _166 = dot(normal, normal) > 9.9999999600419720025001879548654e-13f;
    for (uint m = 0u; m < lane.w; m++)
    {
        MorphEntry _194;
        _194.shape = _186.Load((lane.z + m) * 28 + 0);
        _194.px = asfloat(_186.Load((lane.z + m) * 28 + 4));
        _194.py = asfloat(_186.Load((lane.z + m) * 28 + 8));
        _194.pz = asfloat(_186.Load((lane.z + m) * 28 + 12));
        _194.nx = asfloat(_186.Load((lane.z + m) * 28 + 16));
        _194.ny = asfloat(_186.Load((lane.z + m) * 28 + 20));
        _194.nz = asfloat(_186.Load((lane.z + m) * 28 + 24));
        position += (float3(_194.px, _194.py, _194.pz) * asfloat(_218.Load(_194.shape * 4 + 0)));
        if (_166)
        {
            normal += (float3(_194.nx, _194.ny, _194.nz) * asfloat(_218.Load(_194.shape * 4 + 0)));
        }
    }
    if (lane.y == 0u)
    {
        return;
    }
    float3 blended_position = 0.0f.xxx;
    float3 blended_normal = 0.0f.xxx;
    float3 blended_tangent = 0.0f.xxx;
    float total = 0.0f;
    for (uint i = 0u; i < lane.y; i++)
    {
        InfluenceEntry _288;
        _288.entry = _281.Load((lane.x + i) * 8 + 0);
        _288.weight = asfloat(_281.Load((lane.x + i) * 8 + 4));
        PaletteEntry _303;
        _303.r0 = asfloat(_298.Load4(_288.entry * 48 + 0));
        _303.r1 = asfloat(_298.Load4(_288.entry * 48 + 16));
        _303.r2 = asfloat(_298.Load4(_288.entry * 48 + 32));
        PaletteEntry _743 = { _303.r0, _303.r1, _303.r2 };
        PaletteEntry param = _743;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _288.weight);
        PaletteEntry param_2 = _743;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _288.weight);
        PaletteEntry param_4 = _743;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _288.weight);
        total += _288.weight;
    }
    if (total <= 0.0f)
    {
        return;
    }
    if (abs(total - 1.0f) > 9.9999999747524270787835121154785e-07f)
    {
        float _360 = 1.0f / total;
        blended_position *= _360;
        blended_normal *= _360;
        blended_tangent *= _360;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

float3 line_corner_position(uint vertex)
{
    LineVertex _384;
    _384.px = asfloat(_380.Load(vertex * 32 + 0));
    _384.py = asfloat(_380.Load(vertex * 32 + 4));
    _384.pz = asfloat(_380.Load(vertex * 32 + 8));
    _384.normal = _380.Load(vertex * 32 + 12);
    _384.u = asfloat(_380.Load(vertex * 32 + 16));
    _384.v = asfloat(_380.Load(vertex * 32 + 20));
    _384.tangent = _380.Load(vertex * 32 + 24);
    _384.color = _380.Load(vertex * 32 + 28);
    float3 position = float3(_384.px, _384.py, _384.pz);
    bool _417 = su_camera_position.w > 0.5f;
    bool _425;
    if (_417)
    {
        _425 = (_384.tangent & 536870912u) != 0u;
    }
    else
    {
        _425 = _417;
    }
    if (_425)
    {
        float3 normal = 0.0f.xxx;
        float3 tangent = 0.0f.xxx;
        uint param = vertex;
        uint4 param_1 = deform_lane(param);
        float3 param_2 = position;
        float3 param_3 = normal;
        float3 param_4 = tangent;
        apply_deform(param_1, param_2, param_3, param_4);
        position = param_2;
        normal = param_3;
        tangent = param_4;
    }
    return position;
}

float2 line_quad_corner(uint corner_index)
{
    return _464[corner_index];
}

void emit_line_quad(inout float4 first, inout float4 second, uint corner_index)
{
    uint param = corner_index;
    float2 _474 = line_quad_corner(param);
    float _477 = first.w;
    float _479 = first.z;
    float _480 = _477 - _479;
    float _486 = second.w - second.z;
    bool _488 = _480 < 0.0f;
    bool _490 = _486 < 0.0f;
    if (_488 && _490)
    {
        gl_Position = float4(2.0f, 2.0f, 2.0f, 1.0f);
        v_line = 0.0f.xxxx;
        return;
    }
    if (_488)
    {
        first = lerp(first, second, (_480 / (_480 - _486)).xxxx);
    }
    else
    {
        if (_490)
        {
            second = lerp(second, first, (_486 / (_486 - _480)).xxxx);
        }
    }
    float2 _540 = lu_params.xy * 0.5f;
    float2 _562 = ((second.xy / second.w.xx) * _540) - ((first.xy / first.w.xx) * _540);
    float _565 = length(_562);
    float2 _570;
    if (_565 > 9.9999997473787516355514526367188e-05f)
    {
        _570 = _562 / _565.xx;
    }
    else
    {
        _570 = float2(1.0f, 0.0f);
    }
    float _590 = 0.5f * lu_params.z;
    float _593 = max(_590, 0.5f);
    float _594 = _593 + 0.5f;
    float _597 = _474.x;
    bool _603 = _597 < 0.5f;
    bool4 _607 = _603.xxxx;
    float4 _608 = float4(_607.x ? first.x : second.x, _607.y ? first.y : second.y, _607.z ? first.z : second.z, _607.w ? first.w : second.w);
    float _614 = _474.y * _594;
    float2 _630 = _608.xy + ((((float2(-_570.y, _570.x) * _614) + (_570 * (((_597 * 2.0f) - 1.0f) * _594))) / _540) * _608.w);
    float4 _767 = _608;
    _767.x = _630.x;
    _767.y = _630.y;
    gl_Position = _767;
    float _644;
    if (_603)
    {
        _644 = (-0.5f) - _593;
    }
    else
    {
        _644 = _565 + _594;
    }
    v_line = float4(_614, _644, _565, _590);
}

float4 unpack_color(uint color)
{
    return float4(float(color & 255u), float((color >> uint(8)) & 255u), float((color >> uint(16)) & 255u), float(color >> uint(24))) * 0.0039215688593685626983642578125f.xxxx;
}

float4 line_corner_color(uint vertex)
{
    uint param = _380.Load(vertex * 32 + 28);
    return unpack_color(param);
}

void vert_main()
{
    uint _661 = uint(gl_VertexIndex);
    uint _664 = _661 / 6u;
    uint _667 = 2u * _664;
    uint param = _667;
    uint param_1 = _667 + 1u;
    uint _696 = _661 - (_664 * 6u);
    float4 param_2 = mul(float4(line_corner_position(param), 1.0f), su_view_projection);
    float4 param_3 = mul(float4(line_corner_position(param_1), 1.0f), su_view_projection);
    uint param_4 = _696;
    emit_line_quad(param_2, param_3, param_4);
    uint param_5 = _696;
    uint param_6 = _667 + uint(line_quad_corner(param_5).x);
    v_color = line_corner_color(param_6);
    v_color.w *= lu_params.w;
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    gl_VertexIndex = int(stage_input.gl_VertexIndex);
    vert_main();
    SPIRV_Cross_Output stage_output;
    stage_output.gl_Position = gl_Position;
    stage_output.v_line = v_line;
    stage_output.v_color = v_color;
    return stage_output;
}
