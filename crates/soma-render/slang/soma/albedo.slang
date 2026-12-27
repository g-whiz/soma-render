import soma.constants;

struct Cell
{
    uint first;
    float fraction;
}

Cell cell(float position, uint entries)
{
    float scaled = position * float(entries - 1);
    Cell cell;
    cell.first = min(uint(scaled), entries - 2);
    cell.fraction = scaled - float(cell.first);
    return cell;
}

struct SurfaceCell
{
    Cell alongRoughness;
    Cell alongIndex;

    static SurfaceCell around(float roughness, float indexTerm)
    {
        SurfaceCell surface;
        surface.alongRoughness = cell(roughness, ALBEDO_ROUGHNESSES);
        surface.alongIndex = cell(sqrt(sqrt(indexTerm)), ALBEDO_INDICES);
        return surface;
    }

    uint row(uint corner)
    {
        uint plane = alongIndex.first + corner / 2;
        return ALBEDO_ROUGHNESSES * plane + alongRoughness.first + corner % 2;
    }

    float mixed(float4 corners)
    {
        float2 planes = lerp(corners.xz, corners.yw, alongRoughness.fraction);
        return lerp(planes.x, planes.y, alongIndex.fraction);
    }
}

public struct SpecularAlbedo
{
    public StructuredBuffer<float> directional;
    public StructuredBuffer<float> diffuseIntegral;

    public float directionalAt(float cosine, float roughness, float indexTerm)
    {
        Cell alongCosine = cell(sqrt(cosine), ALBEDO_COSINES);
        SurfaceCell surface = SurfaceCell.around(roughness, indexTerm);
        float4 corners;
        for (uint corner = 0; corner < 4; corner++)
        {
            uint entry = ALBEDO_COSINES * surface.row(corner) + alongCosine.first;
            corners[corner] =
                lerp(directional[entry], directional[entry + 1], alongCosine.fraction);
        }
        return surface.mixed(corners);
    }

    public float diffuseIntegralAt(float roughness, float indexTerm)
    {
        SurfaceCell surface = SurfaceCell.around(roughness, indexTerm);
        float4 corners;
        for (uint corner = 0; corner < 4; corner++)
            corners[corner] = diffuseIntegral[surface.row(corner)];
        return surface.mixed(corners);
    }
}
