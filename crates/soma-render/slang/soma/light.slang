import soma.constants;
import soma.direction;
import soma.random;
__exported import soma.color;

public static const float FARTHEST = 3.40282347e38;

static const float VISIBLE_PART_OF_DISTANCE = 1.0 - 1.0e-4;

public float beforeLight(float distance)
{
    return VISIBLE_PART_OF_DISTANCE * distance;
}

public struct LightSample<C : IColor>
{
    public float3 incoming;
    public float distance;
    public C value;
    public float pdf;
    public bool isDelta;
}

public interface ILightSampler<C : IColor>
{
    uint choose(float3 position, uint random);
    float choicePdf(uint light, float3 position);
    LightSample<C> sample(uint light, float3 position, uint4 random, C.Domain domain);
    float pdf(uint light, float3 position, float3 direction);
}

public struct LightHit
{
    public bool isFound;
    public float distance;
}

struct SphereLight
{
    float3 center;
    float radius;

    float haversine(float3 position)
    {
        float3 offset = center - position;
        float ratio = radius * radius / dot(offset, offset);
        return ratio < 1.0 ? 0.5 * ratio / (1.0 + sqrt(1.0 - ratio)) : 0.0;
    }

    LightHit intersect(float3 origin, float3 direction)
    {
        float3 offset = center - origin;
        float along = dot(offset, direction);
        float3 across = offset - along * direction;
        float remainder = radius * radius - dot(across, across);
        LightHit hit;
        hit.distance = along - sqrt(max(remainder, 0.0));
        hit.isFound = haversine(origin) > 0.0 && along > 0.0 && remainder >= 0.0;
        return hit;
    }
}

struct RectangleLight
{
    float3 center;
    float3 edge1;
    float3 edge2;
    float3 normal;
    float area;

    float pdf(float3 direction, float distance)
    {
        float cosine = -dot(direction, normal);
        return cosine > 0.0 ? distance * distance / (cosine * area) : 0.0;
    }

    LightHit intersect(float3 origin, float3 direction)
    {
        float cosine = -dot(direction, normal);
        float height = dot(origin - center, normal);
        LightHit hit = {};
        if (!(cosine > 0.0 && height > 0.0))
            return hit;
        hit.distance = height / cosine;
        float3 inPlane = origin - center + hit.distance * direction;
        float along1 = dot(cross(inPlane, edge2), normal);
        float along2 = dot(cross(edge1, inPlane), normal);
        hit.isFound = abs(along1) <= 0.5 * area && abs(along2) <= 0.5 * area;
        return hit;
    }
}

struct DistantLight
{
    float haversine;
    float3 towards;

    bool covers(float3 direction)
    {
        float3 chord = direction - towards;
        return haversine > 0.0 && 0.25 * dot(chord, chord) <= haversine;
    }
}

public struct LightTable
{
    public StructuredBuffer<float4> records;
    public uint count;

    float4 element(uint light, uint index)
    {
        return records[LIGHT_ELEMENTS * light + index];
    }

    float kind(uint light)
    {
        return element(light, 0).w;
    }

    SphereLight sphere(uint light)
    {
        return { element(light, 0).xyz, element(light, 1).x };
    }

    RectangleLight rectangle(uint light)
    {
        float4 facing = element(light, 3);
        return {
            element(light, 0).xyz,
            element(light, 1).xyz,
            element(light, 2).xyz,
            facing.xyz,
            facing.w,
        };
    }

    DistantLight distant(uint light)
    {
        return { element(light, 0).x, element(light, 1).xyz };
    }

    SpectrumRecord emission(uint light)
    {
        return { element(light, 4), element(light, 5) };
    }
}

public struct UniformLights<C : IColor> : ILightSampler<C>
{
    public LightTable table;

    public C emission(uint light, C.Domain domain)
    {
        return C.evaluate(table.emission(light), domain);
    }

    public uint choose(float3 position, uint random)
    {
        return ((random >> 10) * table.count) >> 22;
    }

    public float choicePdf(uint light, float3 position)
    {
        return 1.0 / float(table.count);
    }

    public LightSample<C> sample(uint light, float3 position, uint4 random, C.Domain domain)
    {
        float2 numbers = unitNumbers(random).xy;
        float kind = table.kind(light);
        LightSample<C> result;
        result.isDelta = false;
        if (kind == SPHERE_LIGHT)
        {
            SphereLight sphere = table.sphere(light);
            float haversine = sphere.haversine(position);
            float3 axis = normalize(sphere.center - position);
            result.incoming = directionInCone(axis, haversine, numbers);
            result.distance = sphere.intersect(position, result.incoming).distance;
            result.pdf = haversine > 0.0 ? 1.0 / solidAngleOfCone(haversine) : 0.0;
        }
        else if (kind == RECTANGLE_LIGHT)
        {
            RectangleLight rectangle = table.rectangle(light);
            float2 place = numbers - 0.5;
            float3 offset = rectangle.center - position + place.x * rectangle.edge1
                + place.y * rectangle.edge2;
            result.distance = length(offset);
            result.incoming = offset / result.distance;
            result.pdf = rectangle.pdf(result.incoming, result.distance);
        }
        else
        {
            DistantLight distant = table.distant(light);
            result.isDelta = distant.haversine == 0.0;
            result.distance = FARTHEST;
            result.incoming = result.isDelta
                ? distant.towards
                : directionInCone(distant.towards, distant.haversine, numbers);
            result.pdf = result.isDelta ? 1.0 : 1.0 / solidAngleOfCone(distant.haversine);
        }
        result.value = result.pdf > 0.0 ? emission(light, domain) : C.constant(0.0);
        return result;
    }

    public float pdf(uint light, float3 position, float3 direction)
    {
        float kind = table.kind(light);
        if (kind == SPHERE_LIGHT)
        {
            SphereLight sphere = table.sphere(light);
            return sphere.intersect(position, direction).isFound
                ? 1.0 / solidAngleOfCone(sphere.haversine(position))
                : 0.0;
        }
        if (kind == RECTANGLE_LIGHT)
        {
            RectangleLight rectangle = table.rectangle(light);
            LightHit hit = rectangle.intersect(position, direction);
            return hit.isFound ? rectangle.pdf(direction, hit.distance) : 0.0;
        }
        DistantLight distant = table.distant(light);
        return distant.covers(direction) ? 1.0 / solidAngleOfCone(distant.haversine) : 0.0;
    }

    public LightHit intersect(uint light, float3 origin, float3 direction)
    {
        float kind = table.kind(light);
        if (kind == SPHERE_LIGHT)
            return table.sphere(light).intersect(origin, direction);
        if (kind == RECTANGLE_LIGHT)
            return table.rectangle(light).intersect(origin, direction);
        return { table.distant(light).covers(direction), FARTHEST };
    }
}
