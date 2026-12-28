import soma.microfacet;
import soma.scene;
__exported import soma.color;

public static const uint NO_MEDIUM = 0;

public struct Medium<C : IColor>
{
    C color;
    float absorptionLength;
    public float squaredIndex;

    public static This load(SceneData scene, uint medium, C.Domain domain)
    {
        This result;
        result.color = C.constant(1.0);
        result.absorptionLength = 0.0;
        result.squaredIndex = 1.0;
        if (medium == NO_MEDIUM)
            return result;
        Interior interior = loadInterior(scene, medium - 1);
        float term = reflectionTerm(interior.ior, interior.specularWeight);
        float index = indexOfTerm(term);
        result.squaredIndex = index * index;
        result.absorptionLength = interior.absorptionLength;
        if (interior.absorptionLength > 0.0)
            result.color = C.evaluate(interior.color, domain);
        return result;
    }

    public bool absorbs()
    {
        return absorptionLength > 0.0;
    }

    public C transmittance(float distance)
    {
        return absorbs()
            ? color.raisedTo(distance / absorptionLength)
            : C.constant(1.0);
    }
}
